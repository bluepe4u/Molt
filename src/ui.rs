mod chatgpt;
mod claude;
mod controls;
mod dialogs;
mod direct;
mod followup;
mod inbox;
mod layout;
use layout::{DRAWER_FRACTION, sidebar_width};
pub(crate) use layout::{name_galley, name_line};
pub(crate) mod panels;
mod picker;
mod plans;
mod reply;
mod review;
pub(crate) use review::ReviewDraft;
pub(crate) mod scroll;
use scroll::NamedScroll;
mod settings;
mod setup;
use crate::{
    ChatId, Delivery, Dialog, Molt,
    agent::{Risk, Role, SHELL, risks},
    art::*,
    workbench::View,
};
pub(crate) use dialogs::Overlay;
use eframe::egui::*;
pub(crate) use picker::ModelPicker;
pub(crate) use settings::Page;
pub(crate) use setup::Setup;
use std::{path::Path, sync::atomic::Ordering, time::Instant};
fn folder(path: &Path) -> String {
    if path.as_os_str().is_empty() {
        return "No folder".into();
    }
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
pub(crate) fn named_button(ui: &Ui, hit: &Response, label: &str) {
    hit.widget_info(|| {
        WidgetInfo::labeled(
            WidgetType::Button,
            hit.enabled() && hit.sense.senses_click(),
            label,
        )
    });
    focus_ring(ui, hit);
}
pub(crate) fn named_input(response: Response, label: &str) -> Response {
    response
        .ctx
        .accesskit_node_builder(response.id, |node| node.set_label(label));
    response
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
/// Shared feedback for custom-painted rows. Presses are immediate; fades
/// finish on their own and never schedule work while the pointer is still.
pub(crate) fn row_fill(ui: &Ui, hit: &Response, selected: bool) {
    if !ui.is_rect_visible(hit.rect) {
        return;
    }
    let c = controls::palette(ui);
    let hot = hit.enabled() && (hit.hovered() || hit.has_focus());
    let duration = ui.style().animation_time;
    let t = if duration == 0. {
        f32::from(hot)
    } else {
        ui.ctx().animate_bool_with_time_and_easing(
            hit.id.with("row-tint"),
            hot,
            duration,
            emath::easing::quadratic_out,
        )
    };
    let fill = if hit.is_pointer_button_down_on() {
        c.hover.lerp_to_gamma(c.ink, 0.10)
    } else if selected {
        c.hover.lerp_to_gamma(c.ink, 0.045 * t)
    } else {
        c.hover.gamma_multiply(t)
    };
    if fill != Color32::TRANSPARENT {
        ui.painter().rect_filled(hit.rect, 7., fill);
    }
}
fn chip_hover(ui: &Ui, hit: &Response, reduced: bool) -> f32 {
    let hot = hit.sense.senses_click() && (hit.hovered() || hit.has_focus());
    if reduced {
        return f32::from(hot);
    }
    ui.ctx().animate_bool_with_time_and_easing(
        hit.id.with("hover"),
        hot,
        0.12,
        emath::easing::quadratic_out,
    )
}
fn chip_tint(ui: &Ui, hit: &Response, reduced: bool, c: Palette) -> Color32 {
    c.muted.lerp_to_gamma(c.ink, chip_hover(ui, hit, reduced))
}
fn chip(ui: &Ui, hit: &Response, reduced: bool, c: Palette) -> Color32 {
    let hover = chip_hover(ui, hit, reduced);
    if hit.is_pointer_button_down_on() {
        ui.painter()
            .rect_filled(hit.rect, 7., c.hover.lerp_to_gamma(c.ink, 0.1));
    } else if hover > 0. {
        ui.painter()
            .rect_filled(hit.rect, 7., c.hover.gamma_multiply(hover));
    }
    c.muted.lerp_to_gamma(c.ink, hover)
}
/// Solid accent behind the words marks a chat with Full access. Nothing else uses it.
fn access_tag(p: &Painter, at: Pos2, anchor: Align2, c: Palette) -> Rect {
    let label = p.layout_no_wrap(
        crate::Policy::FullAccess.label().into(),
        FontId::proportional(10.5),
        c.bg,
    );
    let r = anchor.anchor_size(at, vec2(label.size().x + 10., 14.));
    p.rect_filled(r, 4., c.accent);
    p.galley(r.center() - label.size() * 0.5, label, c.bg);
    r
}
/// The shield and the mode's name. The composer and the header share one look.
fn access_button(ui: &Ui, hit: &Response, reduced: bool, c: Palette) {
    let p = ui.painter();
    let fill = if hit.is_pointer_button_down_on() {
        c.accent.lerp_to_gamma(c.ink, 0.3)
    } else {
        c.accent
            .lerp_to_gamma(c.ink, 0.15 * chip_hover(ui, hit, reduced))
    };
    p.rect_filled(hit.rect, 7., fill);
    let left = hit.rect.left_center();
    icon(p, left + vec2(13., 0.), Icon::Shield, c.bg);
    text(
        p,
        left + vec2(26., 0.),
        crate::Policy::FullAccess.label(),
        12.,
        c.bg,
    );
}
fn openai_icon(p: &Painter, dot: Pos2, c: Palette) {
    for n in 0..6 {
        let v = Vec2::angled(n as f32 * std::f32::consts::TAU / 6.) * 3.5;
        p.circle_stroke(dot + v, 3.1, Stroke::new(0.9_f32, c.label));
    }
}
/// Non-interactive annotations, separate from the selectable command and decisions.
pub(crate) fn risk_chips(ui: &mut Ui, hints: &[Risk]) {
    if hints.is_empty() {
        return;
    }
    let c = colors(!ui.visuals().dark_mode);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(4., 2.);
        ui.spacing_mut().interact_size.y = 18.;
        for hint in hints {
            let text =
                ui.painter()
                    .layout_no_wrap(hint.label.into(), FontId::proportional(12.), c.ink);
            let (rect, hit) = ui.allocate_exact_size(text.size() + vec2(10., 3.), Sense::hover());
            ui.painter().rect_filled(rect, 6., c.hover);
            ui.painter()
                .galley(rect.center() - text.size() * 0.5, text, c.ink);
            hit.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, hint.label));
            ui.ctx()
                .accesskit_node_builder(hit.id, |node| node.set_description(hint.explanation));
            hit.on_hover_text(hint.explanation);
        }
    });
}
fn provider_icon(p: &Painter, dot: Pos2, provider: crate::provider::Provider, c: Palette) {
    use crate::provider::{Protocol, Provider};
    match provider {
        Provider::Api(crate::provider::Gateway { protocol, .. }) | Provider::Direct(protocol) => {
            match protocol {
                Protocol::Anthropic => provider_icon(p, dot, Provider::Claude, c),
                Protocol::OpenAI => openai_icon(p, dot, c),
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
        Provider::Claude | Provider::ClaudeCode => {
            for n in 0..7 {
                let v = Vec2::angled(n as f32 * std::f32::consts::PI / 7.) * 6.;
                p.line_segment([dot - v, dot + v], Stroke::new(1_f32, c.accent));
            }
        }
        Provider::OpenAI => openai_icon(p, dot, c),
        _ => icon(p, dot, Icon::Chat, c.muted),
    }
}
fn glyph(ui: &mut Ui, center: Pos2, id: &str, kind: Icon, c: Palette) -> bool {
    glyph_in(
        ui,
        Rect::from_center_size(center, Vec2::splat(28.)),
        id,
        kind,
        c,
    )
}
fn glyph_in(ui: &Ui, rect: Rect, label: &str, kind: Icon, c: Palette) -> bool {
    let hit = row(ui, label, rect, true);
    named_button(ui, &hit, label);
    row_fill(ui, &hit, false);
    icon(
        ui.painter(),
        rect.center(),
        kind,
        if hit.hovered() || hit.has_focus() {
            c.ink
        } else {
            c.muted
        },
    );
    hit.on_hover_text(label).clicked()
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
    pub(crate) fn dismiss_dialog(&mut self) {
        self.set_dialog(None);
    }
    fn open(&mut self, dialog: Dialog) {
        self.set_dialog(Some(dialog));
    }
    fn set_dialog(&mut self, dialog: Option<Dialog>) {
        self.overlay = Default::default();
        self.picker = ModelPicker::default();
        self.dialog = dialog;
        self.search.clear();
        self.focus = dialog.is_none();
    }
    fn popup(&mut self, dialog: Dialog, r: Rect) {
        self.open(dialog);
        self.overlay.anchor = Some(r);
    }
    pub(crate) fn close_drawer(&mut self) {
        self.bench.hide();
        self.activity = None;
        self.focus = true;
    }
    fn activity(&mut self) {
        if self.activity.is_some() {
            self.close_drawer();
        } else {
            self.bench.hide();
            self.activity = Some(0);
        }
    }
    fn work(&mut self, ctx: &Context, view: View) {
        if !self.session().has_project() {
            self.pick_folder();
            if !self.session().has_project() {
                return;
            }
        }
        self.activity = None;
        let path = self.session().cwd().to_owned();
        self.bench.show_view(ctx, &path, view);
    }
    pub(super) fn desktop(&mut self, ctx: &Context, allow_send_key: bool) {
        self.setup.poll(ctx);
        if self.dialog.is_none() && self.bench.confirm.is_none() {
            if self.inbox.undo.is_some()
                && !self.bench.open
                && !Popup::is_any_open(ctx)
                && ctx
                    .input_mut(|i| !i.modifiers.shift && i.consume_key(Modifiers::COMMAND, Key::Z))
            {
                self.undo_settle();
            }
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
                let drawer = self.bench.open || self.activity.is_some();
                let width = ctx.content_rect().width();
                let show = sidebar_width(width, drawer, self.sidebar) == 0.;
                if show && drawer && sidebar_width(width, true, Some(true)) == 0. {
                    self.close_drawer();
                }
                self.sidebar = Some(show);
            }
        }
        let duration = if self.reduced() { 0. } else { 0.12 };
        if ctx.style().animation_time != duration {
            ctx.style_mut(|style| {
                style.animation_time = duration;
                style.scroll_animation = if duration == 0. {
                    style::ScrollAnimation::none()
                } else {
                    Default::default()
                };
            });
        }
        let c = self.palette();
        CentralPanel::default()
            .frame(Frame::NONE.fill(c.bg))
            .show(ctx, |ui| {
                let mut main = ui.max_rect();
                let drawer = self.bench.open || self.activity.is_some();
                let width = main.width() * DRAWER_FRACTION;
                let bar = sidebar_width(main.width(), drawer, self.sidebar);
                let nav = bar > 0.;
                if nav {
                    self.navigation(ui, bar);
                    main.min.x += bar;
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
                        let reviewing = self.bench.confirm.is_some();
                        self.workspace_panel(&mut space(ui, r.shrink(14.)));
                        if !self.bench.open || (reviewing && self.bench.confirm.is_none()) {
                            self.focus = true;
                        }
                    }
                }
                self.header(ui, main, nav);
                if self.dialog.is_none()
                    && self.bench.terminal_open()
                    && self.bench.confirm.is_none()
                    && self.focus
                {
                    self.bench.terminals.focus(ctx, self.session().cwd());
                    self.focus = false;
                }
                let rendered_chat = self.active;
                let empty = self.session().history.is_empty();
                let hints = self
                    .session()
                    .review()
                    .map(|request| risks(&request.command, self.session().cwd()));
                let review = hints.is_some();
                let gutter = if main.width() < 515. { 24. } else { 32. };
                let w = (main.width() - gutter * 2.).min(760.);
                let x = main.center().x;
                let mut editor_height = layout::draft_height(
                    ui,
                    self.chats[&self.active].draft(),
                    self.prefs.font,
                    w,
                    main.height(),
                );
                if review || self.chats[&self.active].queued.is_some() {
                    editor_height = editor_height.min(124.);
                }
                if self.chats[&self.active].has_attachments() {
                    editor_height += 26.;
                }
                // Follow-ups stay at the same screen position as the worker
                // hands off to a review. Never put Edit under Undo queue.
                let followups = if self.workers.contains_key(&self.active)
                    || self.chats[&self.active].queued.is_some()
                {
                    layout::FOLLOWUP_HEIGHT
                } else {
                    0.
                };
                let review_space = if let Some(hints) = &hints {
                    (284. + 26. * hints.len().div_ceil(3).min(5) as f32)
                        .min(main.height() - editor_height - 136. - followups)
                } else {
                    0.
                };
                let above = review_space + followups;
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
                        if offset < 185. || w < 460. { 25. } else { 30. },
                    );
                    self.project_picker(ui, pos2(x, top - 39.), w);
                } else {
                    self.transcript(
                        ui,
                        main.left(),
                        Rect::from_min_max(
                            pos2(dock.left(), 69.),
                            dock.right_top() - vec2(0., 16. + above),
                        ),
                    );
                }
                // A transcript action changed chats. Do not deliver a simultaneous
                // send gesture to the new composer in the old layout.
                if self.active != rendered_chat {
                    ctx.request_repaint();
                    return;
                }
                if let Some(hints) = hints {
                    self.approval(
                        ui,
                        &hints,
                        Rect::from_min_size(
                            dock.min - vec2(0., above),
                            vec2(w, review_space - 10.),
                        ),
                    );
                }
                if !review || self.session().review().is_some() {
                    self.composer(ui, dock, allow_send_key);
                    if !drawer && self.blank_welcome_chat() {
                        self.welcome_strip(ui, dock);
                    }
                }
                let show_error =
                    !self.bench.open && self.bench.has_write_error(self.session().cwd());
                let notice = if show_error {
                    Some("Workspace action failed · View details")
                } else {
                    self.save_error.as_deref().or(self.warning.as_deref())
                };
                if let Some(warning) = notice {
                    let r = Rect::from_center_size(pos2(x, main.bottom() - 14.), vec2(w, 22.));
                    ui.painter().rect_filled(r, 5., c.raised);
                    line(
                        ui.painter(),
                        r.left_center() + vec2(8., 0.),
                        r.width() - 16.,
                        warning,
                        FontId::proportional(12.),
                        c.accent,
                    );
                    let alert = row(ui, "warning", r, true);
                    named_button(ui, &alert, warning);
                    if alert.on_hover_text(warning).clicked() {
                        if show_error {
                            self.work(ctx, View::Changes);
                        } else if self.save_error.is_some() {
                            self.save_due = Some(Instant::now());
                        } else {
                            self.warning = None;
                            self.focus = true;
                        }
                    }
                } else if self.dialog.is_none() && !self.bench.open {
                    self.settle_toast(ui, pos2(x, main.bottom() - 20.), w);
                }
            });
        if let Some(dialog) = self.dialog {
            self.dialog_ui(ctx, dialog);
        }
    }
    fn navigation(&mut self, ui: &mut Ui, bar: f32) {
        let p = ui.painter().clone();
        let c = self.palette();
        let h = ui.max_rect().height();
        let compact = h < 680.;
        let stride = if compact { 35. } else { 41. };
        p.rect_filled(Rect::from_min_size(Pos2::ZERO, vec2(bar, h)), 0., c.side);
        p.vline(bar, 0.0..=h, Stroke::new(1_f32, c.edge));
        let active_count = self
            .chats
            .values()
            .filter(|chat| chat.in_inbox() && (self.running(chat.id) || chat.attention().is_some()))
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
        if glyph(ui, pos2(bar - 26., 51.), "Hide sidebar", Icon::Panel, c) {
            self.sidebar = Some(false);
        }
        for (n, (label, kind, key)) in [
            ("New conversation", Icon::Plus, "N"),
            ("Search", Icon::Search, "K"),
            ("Activity", Icon::Activity, ""),
        ]
        .into_iter()
        .enumerate()
        {
            let r = Rect::from_min_size(
                pos2(10., 82. + n as f32 * stride),
                vec2(bar - 20., stride - 4.),
            );
            let res = row(ui, label, r, true);
            named_button(ui, &res, label);
            let selected = n == 2 && self.activity.is_some();
            row_fill(ui, &res, selected);
            icon(
                &p,
                r.left_center() + vec2(17., 0.),
                kind,
                if n == 2 && active_count > 0 {
                    c.accent
                } else {
                    c.muted
                },
            );
            let active = res.hovered() || res.has_focus() || selected;
            text(
                &p,
                r.left_center() + vec2(35., 0.),
                label,
                13.,
                if active { c.ink } else { c.label },
            );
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
                    FontId::proportional(12.),
                    c.accent,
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
        let mut bottom = h - 55.;
        if !self.inbox.selected.is_empty() {
            bottom -= 65.;
            let r = Rect::from_min_size(pos2(10., bottom), vec2(bar - 20., 64.));
            self.bulk_actions(&mut space(ui, r));
        }
        let mut list = space(
            ui,
            Rect::from_min_max(
                pos2(10., 82. + 3. * stride + if compact { 8. } else { 18. }),
                pos2(bar - 7., bottom),
            ),
        );
        ScrollArea::vertical()
            .id_salt("projects")
            .show_named(&mut list, "projects", |ui| {
                ui.spacing_mut().item_spacing.y = 1.;
                self.inbox_list(ui, bar);
            });
        let half = (bar - 24.) * 0.5;
        let r = Rect::from_min_size(pos2(10., h - 47.), vec2(half, 33.));
        let plan = r.translate(vec2(half + 4., 0.));
        let res = row(ui, "settings", r, true);
        named_button(ui, &res, "Settings");
        row_fill(ui, &res, self.dialog == Some(Dialog::Settings));
        icon(&p, r.left_center() + vec2(17., 0.), Icon::Settings, c.muted);
        text(
            &p,
            r.left_center() + vec2(35., 0.),
            "Settings",
            13.,
            c.label,
        );
        if res.clicked() {
            self.open(Dialog::Settings)
        }
        let hit = row(ui, "plan", plan, true);
        named_button(ui, &hit, "Plan limits");
        row_fill(ui, &hit, self.dialog == Some(Dialog::Plan));
        p.circle_stroke(
            plan.left_center() + vec2(15., 0.),
            5.,
            Stroke::new(1_f32, c.muted),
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
    }
    fn project_picker(&mut self, ui: &mut Ui, center: Pos2, w: f32) {
        let c = self.palette();
        if !self.session().has_project() {
            let r = Rect::from_center_size(center, vec2(126., 30.));
            let open = row(ui, "open-folder", r, true);
            named_button(ui, &open, "Open folder");
            row_fill(ui, &open, false);
            icon(
                ui.painter(),
                r.left_center() + vec2(16., 0.),
                Icon::Folder,
                c.muted,
            );
            text(
                ui.painter(),
                r.left_center() + vec2(32., 0.),
                "Open folder…",
                14.,
                c.label,
            );
            if open
                .on_hover_text("Start a new chat in a project folder")
                .clicked()
            {
                self.pick_folder();
            }
            return;
        }
        let cwd = self.session().cwd();
        let name = name_galley(
            ui.painter(),
            &folder(cwd),
            w - 122.,
            FontId::proportional(14.),
            c.ink,
        );
        let r = Rect::from_center_size(center, vec2(119. + name.size().x, 30.));
        let picker = layout::disclose(row(ui, "project", r, true), &cwd.display().to_string());
        named_button(ui, &picker, &format!("Choose project: {}", cwd.display()));
        let p = ui.painter();
        row_fill(ui, &picker, self.dialog == Some(Dialog::Project));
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
    }
    fn header(&mut self, ui: &mut Ui, main: Rect, nav: bool) {
        let c = self.palette();
        let mut x = main.left() + 20.;
        if !nav {
            if ui.ctx().os() == os::OperatingSystem::Mac {
                x += 70.;
            }
            if glyph(ui, pos2(x + 5., 31.), "Show sidebar", Icon::Panel, c) {
                self.sidebar = Some(true);
                if sidebar_width(ui.max_rect().width(), true, self.sidebar) == 0. {
                    self.close_drawer();
                }
            }
            x += 28.;
        }
        let chat = &self.chats[&self.active];
        let empty = chat.session.history.is_empty();
        let mut width = (main.right() - 120. - x).max(0.);
        let p = ui.painter();
        let access = (chat.session.policy == crate::Policy::FullAccess).then(|| {
            let label = p.layout_no_wrap(
                chat.session.policy.label().into(),
                FontId::proportional(12.),
                c.bg,
            );
            let size = vec2(label.size().x + 36., 26.);
            let r = Rect::from_min_size(pos2(main.right() - 126. - size.x, 18.), size);
            width = (r.left() - 10. - x).max(0.);
            r
        });
        let r = Rect::from_min_size(pos2(x, 6.), vec2(width, 50.));
        if !empty {
            name_line(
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
            FontId::proportional(13.),
            c.label,
        );
        // The adjacent Session menu button is the keyboard equivalent.
        let res = ui.interact(r, ui.id().with("session"), Sense::CLICK | Sense::DRAG);
        if res.drag_started() {
            ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
        }
        let tooltip = format!("{}\n{}", chat.title(), chat.session.cwd().display());
        let menu = pos2(main.right() - 102., 31.);
        let res = res.on_hover_text(tooltip);
        if glyph(ui, menu, "Session menu", Icon::More, c)
            || res.clicked()
            || res.secondary_clicked()
        {
            self.popup(
                Dialog::Session,
                Rect::from_center_size(menu, Vec2::splat(28.)),
            )
        }
        if let Some(r) = access {
            // Same menu and same lock as the shield in the composer.
            let hit = row(ui, "access-header", r, !self.running(self.active));
            named_button(ui, &hit, "Full access is on");
            access_button(ui, &hit, self.reduced(), c);
            if hit
                .on_hover_text(crate::Policy::FullAccess.description(self.prefs.share_reads))
                .clicked()
            {
                self.popup(Dialog::Policy, r);
            }
        }
        if !self.session().has_project() {
            if glyph(
                ui,
                pos2(main.right() - 28., 31.),
                "Open project folder",
                Icon::Folder,
                c,
            ) {
                self.pick_folder();
            }
            return;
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
                self.close_drawer();
            } else {
                self.work(ui.ctx(), View::Files(Default::default()))
            }
        }
    }
    /// Nothing without a checkpoint. Returns what the person asks for.
    fn turn_changes(
        &self,
        ui: &mut Ui,
        span: std::ops::Range<usize>,
        height: f32,
    ) -> Option<(reply::TurnAsk, usize)> {
        let history = &self.session().history;
        let turn = self.turns.get(self.active, span.start)?;
        let ran = |i: usize| {
            let entry = &history[i];
            entry.role == Role::Command
                && !entry.text.starts_with("Native read: ")
                && !entry.text.starts_with("Not run: ")
                && history.get(i + 1).is_none_or(|next| {
                    next.auto_block().is_none()
                        && !(next.role == Role::Notice && next.text.starts_with("Command not run."))
                })
        };
        // A copy can outlive the messages it was made for, for example when Molt
        // was killed before saving them. Never show it on another turn.
        if !turn.commands.iter().all(|&i| span.contains(&i) && ran(i)) {
            return None;
        }
        let known = turn.whole && !span.clone().any(|i| ran(i) && !turn.commands.contains(&i));
        let partial = turn.lost || !known;
        ui.push_id((self.active, "turn-changes", span.start), |ui| {
            reply::turn_changes(ui, turn, partial, known, height, self.palette())
        })
        .inner
        .map(|ask| (ask, span.start))
    }
    fn transcript(&mut self, ui: &mut Ui, left: f32, r: Rect) {
        let mut file_preview = None;
        let mut fork = false;
        let mut redraft = false;
        let mut turn_ask = None;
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
            .show_named(&mut space(ui, r), "conversation", |ui| {
                ui.set_max_width(r.width());
                let compact = self.prefs.compact;
                ui.spacing_mut().item_spacing.y = if compact { 2. } else { 4. };
                let boundary = self.session().chat_only_boundary();
                // A running script streams into its own closed row. Showing the
                // output below it would flash by and vanish when the script ends.
                let running = self
                    .workers
                    .get(&self.active)
                    .filter(|w| w.shell)
                    .and_then(|w| {
                        let last = self.session().history.len().checked_sub(1)?;
                        (self.session().history[last].role == Role::Command)
                            .then_some((last, &w.preview))
                    });
                // Partial output of a script that did not finish stays in that row
                // too. Launching any job clears it, so it belongs to the last one.
                let stopped = self
                    .interrupted
                    .get(&self.active)
                    .filter(|view| view.has_output())
                    .and_then(|view| {
                        let history = &self.session().history;
                        let last = history.iter().rposition(|e| e.role == Role::Command)?;
                        Some((last, view))
                    });
                let height = (r.height() * 0.5).min(320.);
                let mut start = None;
                for (idx, entry) in self.session().history.iter().enumerate() {
                    if self.chats[&self.active].turn_starts.contains(&idx)
                        && let Some(start) = start.replace(idx)
                    {
                        turn_ask = turn_ask.or(self.turn_changes(ui, start..idx, height));
                    }
                    if boundary == Some(idx) {
                        ui.separator();
                        ui.weak("Chat only starts here. Earlier messages are not sent.");
                    }
                    // Approvals take no space. Expanding the command shows the reason.
                    if entry.auto_approval().is_some() {
                        continue;
                    }
                    ui.push_id((self.active, idx), |ui| {
                        if jump == Some(idx) {
                            ui.scroll_to_cursor(Some(Align::TOP));
                        }
                        match entry.role {
                            Role::User => {
                                if idx > 0 {
                                    ui.add_space(if compact { gap::XS } else { gap::MD });
                                }
                                Frame::new()
                                    .fill(c.side)
                                    .stroke(Stroke::new(1_f32, c.edge))
                                    .corner_radius(12.)
                                    .inner_margin(Margin::symmetric(
                                        14,
                                        if compact { 7 } else { 11 },
                                    ))
                                    .show(ui, |ui| {
                                        ui.set_min_width(ui.available_width());
                                        ui.add(
                                            Label::new(
                                                RichText::new(&entry.text)
                                                    .size(size)
                                                    .line_height(Some(reply::leading(size))),
                                            )
                                            .wrap()
                                            .selectable(true),
                                        );
                                    });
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
                                let approval = idx
                                    .checked_sub(1)
                                    .and_then(|i| history[i].auto_approval())
                                    .filter(|reason| !reason.is_empty());
                                if let Some(reason) = output.and_then(|e| e.auto_block()) {
                                    let note = if reason.is_empty() {
                                        "Not run".to_owned()
                                    } else {
                                        format!("Not run · {reason}")
                                    };
                                    ui.add(
                                        Label::new(
                                            RichText::new(note).color(c.accent),
                                        )
                                        .wrap()
                                        .selectable(true),
                                    );
                                }
                                let live =
                                    running.and_then(|(last, view)| (last == idx).then_some(view));
                                let partial =
                                    stopped.and_then(|(last, view)| (last == idx).then_some(view));
                                if reply::command_row(ui, title, elapsed, c) {
                                    // Above the scrolling box, so long output cannot hide it.
                                    if partial.is_some() {
                                        reply::interrupted(ui, c);
                                    }
                                    let shown = ScrollArea::vertical()
                                        .id_salt("command-detail")
                                        .stick_to_bottom(live.or(partial).is_some())
                                        .max_height(height)
                                        .show_named(ui, "command details", |ui| {
                                            if let Some(reason) = approval {
                                                ui.add(
                                                    Label::new(
                                                        RichText::new(format!(
                                                            "Auto-approved · {reason}"
                                                        ))
                                                        .size(12.)
                                                        .color(c.muted),
                                                    )
                                                    .wrap()
                                                    .selectable(true),
                                                );
                                            }
                                            if entry.role == Role::Command {
                                                reply::literal(ui, "Command", &entry.text, c);
                                            } else {
                                                reply::literal(ui, "Output", &entry.text, c);
                                            }
                                            if let Some(output) = output {
                                                ui.separator();
                                                reply::result(ui, &entry.text, &output.text, c);
                                            } else if let Some(view) = live {
                                                ui.separator();
                                                reply::live_output(ui, view, c);
                                            } else if let Some(view) = partial {
                                                ui.separator();
                                                reply::output(ui, view);
                                            }
                                        });
                                    // The box scrolls to its end one frame after it grows.
                                    // Without that frame steady output keeps its last line cut.
                                    let id = ui.id().with("command-height");
                                    let height = shown.content_size.y;
                                    let before = ui.data_mut(|d| {
                                        std::mem::replace(d.get_temp_mut_or(id, height), height)
                                    });
                                    if live.is_some() && height > before {
                                        ui.ctx().request_repaint();
                                    }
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
                                reply::show(ui, &entry.text, size, c);
                                let references = reply::references(&entry.text);
                                if self.session().has_project() && !references.is_empty() {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.weak("Mentioned paths · not checked");
                                        for path in references {
                                            if ui
                                                .small_button(shorten(path, 32))
                                                .on_hover_text(format!("Check for {path} in this project and preview it if available."))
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
                                        && !self.chats[&self.active].retired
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
                        if !matches!(entry.role, Role::Command | Role::Output) {
                            ui.add_space(if compact { gap::XS } else { gap::MD });
                        }
                    });
                }
                if boundary == Some(self.session().history.len()) {
                    ui.separator();
                    ui.colored_label(c.accent, "Chat only will start fresh. Earlier messages are visible but won’t be sent.");
                }
                if !self.running(self.active)
                    && !self.workspace_locked()
                    && self.bench.confirm.is_none()
                    && self.session().unanswered_message().is_some()
                {
                    redraft = ui.small_button("Edit in new chat")
                        .on_hover_text("Copy only your message, without history or attachments. Nothing is sent.")
                        .clicked();
                }
                if running.or(stopped).is_some() {
                    // Already in the command row above.
                } else if let Some(worker) = self.workers.get(&self.active) {
                    reply::preview(ui, &worker.preview, worker.shell, false, size, c);
                } else if let Some(preview) = self.interrupted.get(&self.active) {
                    reply::preview(
                        ui,
                        preview,
                        preview.has_output(),
                        true,
                        size,
                        c,
                    );
                }
                // The last turn is still going while it works or waits for a decision.
                if let Some(start) = start
                    && !self.workers.contains_key(&self.active)
                    && self.session().review().is_none()
                {
                    let end = self.session().history.len();
                    turn_ask = turn_ask.or(self.turn_changes(ui, start..end, height));
                }
                if follow {
                    ui.scroll_to_cursor(Some(Align::BOTTOM));
                }
            });
        if redraft
            && self.dialog.is_none()
            && let Some(text) = self.session().unanswered_message()
        {
            let source = &self.chats[&self.active];
            let mut chat = crate::Chat::new(source.session.cwd().into());
            chat.tree = source.tree.clone();
            chat.session.model = source.session.model.clone();
            chat.session.boundaries = source.session.boundaries.clone();
            if !source.session.policy.runs_unattended() {
                chat.session.policy = source.session.policy;
            }
            *chat.draft_mut() = text.into();
            let id = self.insert_chat(chat);
            self.select(id);
            return;
        }
        if fork {
            self.fork_chat(self.active);
            return;
        }
        if let Some(view) = file_preview {
            self.work(ui.ctx(), view);
        }
        if let Some((ask, start)) = turn_ask
            && let Some(store) = &self.store
        {
            let store = store.root.clone();
            match ask {
                reply::TurnAsk::Recovery => self.work(ui.ctx(), View::Checkpoints(store)),
                reply::TurnAsk::Undo => {
                    self.activity = None;
                    let root = self.session().cwd().to_owned();
                    let turn = (self.active, start);
                    self.bench.review_undo(ui.ctx(), &root, &store, turn);
                }
            }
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
        if let Some((id, at)) = self.acknowledged
            && id == self.active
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
    fn composer(&mut self, ui: &mut Ui, r: Rect, allow_send_key: bool) {
        let c = self.palette();
        let reduced = self.reduced();
        let running = self.workers.contains_key(&self.active);
        let chat_only = self.session().policy == crate::Policy::ChatOnly;
        let id = Id::new((
            if chat_only {
                "chat-only-draft"
            } else {
                "draft"
            },
            self.active,
        ));
        if self.dialog.is_some() || self.bench.confirm.is_some() {
            ui.memory_mut(|m| m.surrender_focus(id));
        }
        let p = ui.painter().clone();
        let restore_focus = self.dialog.is_none()
            && self.session().review().is_none()
            && self.bench.confirm.is_none()
            && (ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::F6))
                || (self.focus && !self.bench.terminal_open()));
        if restore_focus {
            ui.memory_mut(|m| m.request_focus(id));
        }
        let focused = ui.memory(|m| m.has_focus(id));
        let key =
            if allow_send_key && self.dialog.is_none() && focused && self.bench.confirm.is_none() {
                ui.input(|i| {
                    i.events.iter().find_map(|event| {
                        let Event::Key {
                            key: Key::Enter,
                            pressed: true,
                            repeat: false,
                            modifiers,
                            ..
                        } = event
                        else {
                            return None;
                        };
                        if modifiers.is_none() {
                            Some(Delivery::Here)
                        } else if modifiers.matches_exact(Modifiers::COMMAND)
                            && self.session().history.is_empty()
                        {
                            Some(Delivery::Background)
                        } else {
                            None
                        }
                    })
                })
            } else {
                None
            };
        let focus = if reduced {
            f32::from(focused)
        } else {
            ui.ctx().animate_bool_with_time_and_easing(
                id.with("ring"),
                focused,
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
            if self.session().policy == crate::Policy::FullAccess {
                Stroke::new(1_f32 + 0.5 * focus, c.accent)
            } else {
                Stroke::new(1_f32, c.edge.lerp_to_gamma(c.faint, 0.82 * focus))
            },
            StrokeKind::Inside,
        );
        let mut inner = r - layout::EDITOR_INSET;
        let queued = self.chats[&self.active].queued.is_some();
        if !running && queued {
            // With Undo queue pinned above, the editor can use the bottom row.
            inner.max.y += layout::FOLLOWUP_HEIGHT;
        }
        let attached = &mut self.chats[&self.active].attachments;
        if !chat_only && !attached.is_empty() {
            let mut bar = space(ui, Rect::from_min_size(inner.min, vec2(inner.width(), 24.)));
            let remove = bar
                .horizontal(|ui| {
                    ui.weak(format!("Attached text · {} bytes", attached.len()));
                    ui.small_button("Remove attachments").clicked()
                })
                .inner;
            if remove {
                attached.clear();
                self.dirty();
            }
            inner.min.y += 26.;
        }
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
        let chat = &mut self.chats[&self.active];
        let editor = ScrollArea::vertical()
            .id_salt(("editor", self.active))
            .show_named(&mut space(ui, inner), "message", |ui| {
                let editor = TextEdit::multiline(chat.draft_mut())
                    .id(id)
                    .desired_width(f32::INFINITY)
                    .desired_rows(1)
                    .frame(false)
                    .margin(layout::TEXT_MARGIN)
                    .font(layout::draft_font(self.prefs.font))
                    .hint_text(RichText::new("Ask anything, or describe a task").color(c.faint))
                    .return_key(KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter))
                    .show(ui);
                // TextEdit follows edits, but not an unchanged cursor when lines
                // rewrap. Only reveal it on reflow/refocus, not on manual scroll.
                let geometry = (inner.size(), self.prefs.font, ui.ctx().pixels_per_point());
                let reflow = ui.data_mut(|d| {
                    let last = d.get_temp_mut_or_default(id.with("geometry"));
                    std::mem::replace(last, geometry) != geometry
                });
                if (reflow || restore_focus)
                    && editor.response.has_focus()
                    && let Some(cursor) = editor.cursor_range
                {
                    let caret = editor
                        .galley
                        .pos_from_cursor(cursor.primary)
                        .translate(editor.galley_pos.to_vec2());
                    ui.scroll_to_rect_animation(
                        caret + layout::TEXT_MARGIN,
                        None,
                        style::ScrollAnimation::none(),
                    );
                }
                editor.response
            })
            .inner;
        let editor = named_input(editor, "Message");
        // On the first frame after a modal closes egui still guards its layer.
        // Request after registration as well, so the next keystroke goes to the draft.
        if restore_focus {
            editor.request_focus();
            self.focus = false;
        }
        if editor.changed() {
            // Once typing resumes, Cmd+Z belongs to the editor again.
            self.inbox.undo = None;
            // TextEdit processes paste and line breaks after this frame’s dock measurement.
            ui.ctx().request_repaint();
            self.dirty();
        }
        if self.running(self.active) {
            let y = if running || queued {
                r.top() - layout::FOLLOWUP_HEIGHT * 0.5
            } else {
                r.bottom() - 24.
            };
            let bar = Rect::from_center_size(pos2(r.center().x, y), vec2(r.width() - 24., 30.));
            self.followups(ui, bar, key.is_some());
            if !running {
                return;
            }
        }
        let center = r.right_bottom() - vec2(26., 24.);
        let y = center.y;
        let left = r.left();
        let valid = self.prefs.enabled(&self.session().model);
        let blocked = self.setup.blocked(self.session().model.provider);
        let ready = valid
            && blocked.is_none()
            && !self.workspace_locked()
            && self.bench.confirm.is_none()
            && (!self.chats[&self.active].draft().trim().is_empty()
                || self.chats[&self.active].has_attachments());
        let project = self.session().has_project();
        if project {
            let attach = row(
                ui,
                "attach",
                Rect::from_center_size(pos2(left + 23., y), Vec2::splat(28.)),
                !chat_only,
            );
            let tint = chip(ui, &attach, reduced, c);
            named_button(ui, &attach, "Attach project text");
            icon(&p, attach.rect.center(), Icon::Plus, tint);
            if !chat_only && attach.on_hover_text("Attach project text").clicked() {
                self.work(ui.ctx(), View::Files(Default::default()));
            }
        }
        if !cfg!(test) && !chat_only {
            self.bench
                .branch_hint(ui.ctx(), self.chats[&self.active].session.cwd());
        }
        let branch = if self.bench.branch.is_empty() {
            self.chats[&self.active]
                .tree
                .as_ref()
                .map(|t| t.branch())
                .unwrap_or_else(|| "Git".into())
        } else {
            self.bench.branch.clone()
        };
        let model = &self.session().model;
        let caption = if running {
            let w = &self.workers[&self.active];
            if w.stop.load(Ordering::Relaxed) {
                "Stopping…".into()
            } else if self.session().judging() {
                "Reviewing script…".into()
            } else if w.shell {
                "Running command…".into()
            } else {
                format!("{} working…", model.provider.name())
            }
        } else if model.provider.retired() {
            format!("{} · {}", model.provider.name(), model.label())
        } else if matches!(model.provider, crate::provider::Provider::OpenAI) {
            format!("ChatGPT · {}", model.label())
        } else if model.provider == crate::provider::Provider::ClaudeCode {
            format!("Plan · {}", model.label())
        } else if matches!(model.provider, crate::provider::Provider::Direct(_)) {
            format!("Direct API · {}", model.label())
        } else if matches!(model.provider, crate::provider::Provider::Api(_)) {
            format!("Gateway API · {}", model.label())
        } else {
            model.label().into()
        };
        let right = center.x - 21.;
        let font = FontId::proportional(12.5);
        // Keep the version and billing route before optional effort text.

        let policy = self.session().policy;
        let policy_width = p
            .layout_no_wrap(policy.label().into(), FontId::proportional(12.), c.ink)
            .size()
            .x
            + 34.;
        // Reserve Send, the full approval label and the model before spending
        // space on the branch. Drop its chevron before dropping the label.
        let git_left = left + if project { 43. } else { 10. };
        let budget = right - git_left - 9. - policy_width - 53.;
        let mut name_width = p
            .layout_no_wrap(caption.clone(), font.clone(), c.ink)
            .size()
            .x;
        let mut caption = caption.as_str();
        if model.provider == crate::provider::Provider::OpenAI
            && budget - name_width < if branch == "Git" { 54. } else { 94. }
            && let Some(short) = caption.strip_prefix("ChatGPT · ")
        {
            caption = short;
            name_width = p.layout_no_wrap(short.into(), font.clone(), c.ink).size().x;
        }
        let access_left = if project {
            let branch_budget =
                (budget - name_width).clamp(28., (r.width() * 0.36).clamp(174., 270.));
            let chevron = branch_budget >= 118.;
            let padding = if chevron { 50. } else { 34. };
            let branch_w = if branch_budget < 58. {
                28.
            } else {
                (p.layout_no_wrap(branch.clone(), font.clone(), c.muted)
                    .size()
                    .x
                    + padding)
                    .min(branch_budget)
            };
            let git = Rect::from_min_size(pos2(git_left, y - 13.), vec2(branch_w, 26.));
            let branch_select = row(ui, "branch", git, true);
            named_button(
                ui,
                &branch_select,
                &format!("Git status and branches: {branch}"),
            );
            let tint = chip(ui, &branch_select, reduced, c);
            icon(&p, git.left_center() + vec2(15., 0.), Icon::Branch, tint);
            if branch_w > 28. {
                name_line(
                    &p,
                    git.left_center() + vec2(27., 0.),
                    branch_w - padding,
                    &branch,
                    font.clone(),
                    tint,
                );
                if chevron {
                    icon(&p, git.right_center() - vec2(12., 0.), Icon::Down, c.faint);
                }
            }
            if layout::disclose(
                branch_select,
                &format!("{branch} · Git status and branches"),
            )
            .clicked()
            {
                self.work(ui.ctx(), View::Changes);
            }
            git.right() + 3.
        } else {
            git_left
        };
        let rect = Rect::from_min_size(pos2(access_left, y - 13.), vec2(policy_width, 26.));
        let access = row(ui, "access", rect, project && !self.running(self.active));
        named_button(ui, &access, &format!("Approval mode: {}", policy.label()));
        if policy == crate::Policy::FullAccess {
            access_button(ui, &access, reduced, c);
        } else {
            let control = chip(ui, &access, reduced, c);
            let tint = if !project {
                c.muted
            } else if policy == crate::Policy::Manual {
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
        }
        if access
            .on_hover_text(policy.description(self.prefs.share_reads))
            .clicked()
        {
            self.popup(Dialog::Policy, rect);
        }
        let model = &self.session().model;
        let available = right - rect.right() - 6.;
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
        let name = name_galley(
            &p,
            caption,
            (available - 53. - effort_w).max(1.),
            font,
            c.label,
        );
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
        p.galley(at - vec2(0., name.size().y / 2.), name, c.label);
        if !running {
            icon(
                &p,
                picker.right_center() - vec2(12., 0.),
                Icon::Down,
                c.faint,
            );
        }
        if pick
            .on_hover_text(format!(
                "{} · {}",
                picker::route_name(model.provider),
                model.id
            ))
            .clicked()
        {
            self.popup(Dialog::Model, picker);
        }
        let send = row(
            ui,
            ("send", self.active, running),
            Rect::from_center_size(center, Vec2::splat(30.)),
            ready || running,
        );
        named_button(ui, &send, if running { "Stop" } else { "Send" });
        p.rect_filled(
            send.rect.shrink(2.),
            7.,
            if send.is_pointer_button_down_on() {
                c.muted
            } else if ready || running {
                c.label.lerp_to_gamma(c.ink, chip_hover(ui, &send, reduced))
            } else {
                c.ink.gamma_multiply(0.09)
            },
        );
        icon(
            &p,
            center,
            if running { Icon::Stop } else { Icon::Arrow },
            if ready || running { c.bg } else { c.faint },
        );
        let clicked = send
            .on_hover_text(if running {
                "Stop (Esc)"
            } else {
                "Send (Enter)"
            })
            .clicked();
        let m = &self.session().meter;
        let routine = if running {
            "Esc stops"
        } else if self.session().model.provider.protocol().is_some() {
            "API billing · Confirm before sending"
        } else if !self.session().history.is_empty() {
            "Enter sends · Shift+Enter new line"
        } else if ui.ctx().os() == os::OperatingSystem::Mac {
            "Enter sends · ⌘Enter sends in background · Shift+Enter new line"
        } else {
            "Enter sends · Ctrl+Enter sends in background · Shift+Enter new line"
        };
        let unattended;
        let hint = if self.chats[&self.active].retired {
            "Removed worktree · history only"
        } else if self.workspace_locked() {
            "Workspace update in progress"
        } else if self.bench.terminals.active(self.session().cwd()) {
            "Terminal active · project actions → Terminal"
        } else if self.writer() && !running {
            "Folder busy · use a worktree"
        } else if let Some(reason) = blocked.filter(|_| !running) {
            reason
        } else if !valid && self.session().model.provider.protocol().is_some() {
            "Reconnect this API in Settings → Models"
        } else if !valid {
            "Select a supported provider in a new chat"
        } else if let Some(action) = &self.bench.confirm {
            action.review_hint()
        } else if policy == crate::Policy::FullAccess {
            unattended = format!("Commands run without asking · {routine}");
            &unattended
        } else {
            routine
        };
        let usage = format!("{} tokens   ·   {}s", m.tokens, m.elapsed_s);
        let stats_width = if m.calls > 0 {
            (p.layout_no_wrap(usage.clone(), FontId::proportional(11.5), c.muted)
                .size()
                .x
                + 14.)
                .min(r.width() * 0.44)
        } else {
            0.
        };
        let stats = Rect::from_min_size(
            r.right_bottom() + vec2(-stats_width, 3.),
            vec2(stats_width, 24.),
        );
        let help = Rect::from_min_max(
            r.left_bottom() + vec2(0., 3.),
            stats.left_bottom() - vec2(4., 0.),
        );
        line(
            &p,
            help.left_center() + vec2(6., 0.),
            help.width() - 8.,
            hint,
            FontId::proportional(11.5),
            c.faint,
        );
        let fix = blocked == Some(hint);
        let hint_hit = row(ui, "composer-hint", help, fix).on_hover_text(hint);
        if fix {
            named_button(ui, &hint_hit, hint);
        }
        let manage = fix && hint_hit.clicked();
        if m.calls > 0 && {
            let info = row(ui, "usage", stats, true);
            let tint = chip(ui, &info, reduced, c);
            named_button(ui, &info, "View usage");
            line(
                &p,
                stats.left_center() + vec2(6., 0.),
                stats.width() - 12.,
                &usage,
                FontId::proportional(11.5),
                tint,
            );
            info.on_hover_text(format!(
                "{usage}\n{} calls · {} last input tokens · View usage",
                m.calls, m.context
            ))
            .clicked()
        } {
            self.page = Page::Usage;
            self.open(Dialog::Settings);
        }
        if manage {
            self.open_models();
        } else if running {
            if clicked {
                self.stop()
            }
        } else if ready
            && self.dialog.is_none()
            && self.bench.confirm.is_none()
            && (clicked || key.is_some())
        {
            let delivery = key.unwrap_or(Delivery::Here);
            if !self.session().model.authorized(None) {
                self.open(Dialog::ConfirmTurn);
                self.start_turn_check(ui.ctx(), delivery);
            } else {
                self.send_message(ui.ctx(), self.active, delivery, None);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    mod followup;
    mod interaction;
    mod visual;
    use super::*;
    use crate::agent::{Completion, Reply};
    use serde_json::json;
    use setup::ModelPage;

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
        enter_with(app, ctx, Modifiers::NONE)
    }
    fn enter_with(app: &mut Molt, ctx: &Context, modifiers: Modifiers) -> FullOutput {
        let event = key(Key::Enter, modifiers);
        let mut release = event.clone();
        if let Event::Key { pressed, .. } = &mut release {
            *pressed = false;
        }
        frame(app, ctx, vec![event, release])
    }
    fn fixture() -> (Context, Molt) {
        let ctx = Context::default();
        let mut app = Molt::new(&ctx, Some(std::env::temp_dir()));
        app.splash = None;
        app.setup.fixture();
        app.setup.first_run = false;
        app.sidebar = Some(true); // Exercise the constrained composer with navigation open.
        frame(&mut app, &ctx, vec![]);
        (ctx, app)
    }
    #[test]
    fn visible_only_history_and_unverified_paths_are_labeled() {
        let (ctx, mut app) = fixture();
        let session = &mut app.chats[0].session;
        session.history.push(
            serde_json::from_value(
                json!({"role":"assistant","text":"Did not create `denied.txt`."}),
            )
            .unwrap(),
        );
        session.policy = crate::Policy::ChatOnly;
        session.restored().unwrap();
        frame(&mut app, &ctx, vec![]);
        let output = frame(&mut app, &ctx, vec![]);
        center(&output, "Mentioned paths · not checked");
        center(
            &output,
            "Chat only will start fresh. Earlier messages are visible but won’t be sent.",
        );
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
            for (dialog, page, size) in [
                (None, Page::General, 28.),
                (Some(Dialog::Settings), Page::Models, 30.),
                (Some(Dialog::Settings), Page::About, 56.),
            ] {
                app.dialog = dialog;
                app.page = page;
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
        app.prefs.follow_system = false;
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
    fn system_theme_is_followed_only_when_chosen_and_never_sets_a_timer() {
        let (ctx, mut app) = fixture();
        // A new install follows the system, and starts dark if it says nothing.
        assert!(app.prefs.follow_system && !app.prefs.light);
        for intro in [true, false] {
            for (system_theme, light) in [
                (Some(Theme::Light), true),
                (None, true),
                (Some(Theme::Dark), false),
                (None, false),
                (Some(Theme::Light), true),
                (Some(Theme::Dark), false),
            ] {
                app.splash = intro.then(std::time::Instant::now);
                let mut draw = || {
                    let input = RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(810., 580.))),
                        system_theme,
                        ..Default::default()
                    };
                    ctx.run(input, |ctx| app.show(ctx))
                };
                // The first frame after a change is already in the new theme.
                let first = draw();
                let fill = first.shapes.iter().find_map(|s| match &s.shape {
                    Shape::Rect(r) if r.fill != Color32::TRANSPARENT => Some(r.fill),
                    _ => None,
                });
                assert_eq!(fill, Some(colors(light).bg), "{system_theme:?}");
                assert_eq!(ctx.style().visuals.dark_mode, !light);
                assert!(!ctx.style().visuals.text_cursor.blink);
                if !intro {
                    for _ in 0..20 {
                        draw();
                    }
                    assert_eq!(
                        draw().viewport_output[&ViewportId::ROOT].repaint_delay,
                        std::time::Duration::MAX
                    );
                }
                assert_eq!(app.prefs.light, light);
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
        assert_eq!(app.active, app.chats[1].id);
        assert!(app.chats[1].draft.is_empty());
        assert_eq!(app.chats[0].draft, "line\n");
        assert!(!app.busy());
    }
    #[test]
    fn navigation_does_not_move_a_review() {
        let (ctx, mut app) = fixture();
        let session = &mut app.chats[0].session;
        session.submit("fixture".into(), None);
        session.receive(Ok(Reply::Model(Completion::shell(
            "echo fixture".to_owned(),
            4,
        ))));
        frame(&mut app, &ctx, vec![key(Key::N, Modifiers::COMMAND)]);
        assert_eq!(app.active, app.chats[1].id);
        assert!(!app.busy());
        assert!(app.chats[0].session.review().is_some());
        assert!(app.chats[1].session.approve(1).is_none());
        app.select(app.chats[0].id);
        app.stop();
        assert!(!app.busy());
    }
    #[test]
    fn trash_confirmation_preserves_an_open_review_and_saved_selection() {
        let tmp = tempfile::tempdir().unwrap();
        let (ctx, mut app) = fixture();
        app.store = Some(crate::Store::open(tmp.path(), ctx.clone()).unwrap().0);
        let discarded = app.active;
        app.chats[&discarded].settled = true;
        app.chats[&discarded].trashed = true;
        app.new_chat(std::env::temp_dir());
        let kept = app.active;
        let session = &mut app.chats[&kept].session;
        session.submit("fixture".into(), None);
        session.receive(Ok(Reply::Model(Completion::shell(
            "echo fixture".to_owned(),
            4,
        ))));
        app.open(Dialog::Settings);
        app.page = Page::Trash;
        click(&mut app, &ctx, "Empty Trash…");
        click(&mut app, &ctx, "Cancel");
        assert!(app.chats.contains_key(&discarded));
        click(&mut app, &ctx, "Empty Trash…");
        click(&mut app, &ctx, "Delete permanently");
        assert!(!app.chats.contains_key(&discarded));
        assert_eq!(app.active, kept);
        assert_eq!(app.session().review().unwrap().command, "echo fixture");
        assert!(app.workers.is_empty());
        drop(app);
        let (_store, saved) = crate::Store::open(tmp.path(), ctx).unwrap();
        assert_eq!(saved.chats.len(), 1);
        assert_eq!(saved.chats[saved.active].id, kept);
        assert!(saved.chats[saved.active].session.review().is_none());
    }
    #[test]
    fn text_and_focus_colors_contrast_in_both_themes() {
        // WCAG relative luminance, opaque text on solid panel backgrounds.
        fn luminance(color: Color32) -> f32 {
            let [r, g, b, _] = Rgba::from(color).to_array();
            0.2126 * r + 0.7152 * g + 0.0722 * b
        }
        for palette in [colors(true), colors(false)] {
            for fg in [
                palette.ink,
                palette.label,
                palette.muted,
                palette.faint,
                palette.accent,
            ] {
                for bg in [palette.bg, palette.side, palette.raised, palette.hover] {
                    let (a, b) = (luminance(fg), luminance(bg));
                    let ratio = (a.max(b) + 0.05) / (a.min(b) + 0.05);
                    assert!(ratio >= 4.5, "{fg:?} on {bg:?}: {ratio}");
                }
            }
        }
    }
    #[test]
    fn native_scale_changes_keep_setup_and_literal_review_accessible() {
        // Reuse one window: moving between displays must not need a restart.
        let (ctx, mut app) = fixture();
        ctx.enable_accesskit();
        app.prefs.reduced = true;
        app.prefs.font = 18;
        app.setup.fixture();
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(810., 580.));
        let draw = |app: &mut Molt, scale: f32, events: Vec<Event>| {
            let mut input = RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            };
            input
                .viewports
                .get_mut(&ViewportId::ROOT)
                .unwrap()
                .native_pixels_per_point = Some(scale);
            ctx.run(input, |ctx| app.show(ctx))
        };
        let scales = [1., 1.25, 1.5, 2., 1.];
        for light in [false, true] {
            app.prefs.light = light;
            crate::art::style(&ctx, light);
            for scale in scales {
                draw(&mut app, scale, vec![]);
                let frame = draw(&mut app, scale, vec![]);
                assert_eq!(ctx.pixels_per_point(), scale);
                for label in ["Set up models", "Explore files", "Not now"] {
                    assert!(screen.contains(center(&frame, label)));
                }
                app.open_models();
                for _ in 0..3 {
                    draw(&mut app, scale, vec![]);
                }
                let guide = draw(&mut app, scale, vec![]);
                for label in ["Rescan tools", "Change default", "Ollama", "API gateways"] {
                    assert!(screen.contains(center(&guide, label)));
                }
                draw(&mut app, scale, vec![key(Key::Escape, Modifiers::NONE)]);
                assert!(app.dialog.is_none() && app.workers.is_empty());
            }
        }
        let session = &mut app.chats[0].session;
        session.submit("offline".into(), None);
        let command = "echo '**literal**'";
        session.receive(Ok(Reply::Model(Completion::shell(
            command.to_owned(),
            86400,
        ))));
        draw(&mut app, 1., vec![]);
        draw(&mut app, 1., vec![key(Key::F6, Modifiers::NONE)]);
        for scale in scales {
            let out = draw(&mut app, scale, vec![]);
            for button in ["Deny", "Run once"] {
                assert!(screen.contains(center(&out, button)));
            }
            let tree = out.platform_output.accesskit_update.unwrap();
            assert!(
                tree.nodes
                    .iter()
                    .any(|(id, n)| *id == tree.focus && n.label() == Some("Deny"))
            );
            for literal in [
                "Run this command?",
                &format!("{SHELL}   ·   86400 s limit"),
                "Long timeout · over 30 minutes",
                app.session().cwd().to_str().unwrap(),
                command,
            ] {
                assert!(
                    tree.nodes.iter().any(|(_, n)| n.value() == Some(literal)),
                    "missing {literal} at {scale}"
                );
            }
            assert!(app.session().review().is_some() && app.workers.is_empty());
        }
        draw(&mut app, 1., vec![key(Key::Escape, Modifiers::NONE)]);
        assert!(app.session().review().is_none() && app.workers.is_empty());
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
        session.receive(Ok(Reply::Model(Completion::shell(
            "echo literal **review**".to_owned(),
            4,
        ))));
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
        assert!(ctx.memory(|m| m.has_focus(Id::new(("draft", app.active)))));
    }
    #[test]
    fn review_needs_a_separate_decision() {
        for allow in [false, true] {
            let (ctx, mut app) = fixture();
            let session = &mut app.chats[0].session;
            session.submit("fixture".into(), None);
            session.receive(Ok(Reply::Model(Completion::shell(
                "echo molt-test".to_owned(),
                4,
            ))));
            frame(&mut app, &ctx, vec![]);
            let output = frame(&mut app, &ctx, vec![key(Key::Enter, Modifiers::NONE)]);
            assert_eq!(app.active, app.chats[0].id);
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
            assert_eq!(app.workers.get(&app.active).is_some_and(|w| w.shell), allow);
            if allow {
                // Even if the shell result has arrived, Escape must win over the follow-up.
                while !app.workers.get(&app.active).unwrap().handle.is_finished() {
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
                    let p = t.galley.rect.translate(t.pos.to_vec2()).center();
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
        click_at(app, ctx, pos);
    }
    fn click_at(app: &mut Molt, ctx: &Context, pos: Pos2) {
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
    fn chat_only_switch_keeps_the_project_draft_separate() {
        let (ctx, mut app) = fixture();
        app.chats[0].draft = "File: a.rs\n```\nproject contents\n```".into();
        app.open(Dialog::Session);
        click(&mut app, &ctx, "Chat only");
        assert_eq!(app.session().policy, crate::Policy::ChatOnly);
        assert!(app.chats[0].draft().is_empty());
        app.chats[0].draft_mut().push_str("plain question");
        click(&mut app, &ctx, "Chat only");
        click(&mut app, &ctx, "Plan");
        assert_eq!(app.session().policy, crate::Policy::Plan);
        assert!(app.chats[0].draft().contains("project contents"));
        assert!(app.workers.is_empty());
    }
    #[test]
    fn full_access_requires_separate_confirmation_and_resets_on_new_chat() {
        let (ctx, mut app) = fixture();
        for confirm in [false, true] {
            click(&mut app, &ctx, "Manual");
            click(&mut app, &ctx, "Full access");
            assert!(app.dialog == Some(Dialog::ConfirmFullAccess));
            assert_eq!(app.session().policy, crate::Policy::Manual);
            click(
                &mut app,
                &ctx,
                if confirm {
                    "Enable full access"
                } else {
                    "Cancel"
                },
            );
        }
        assert_eq!(app.session().policy, crate::Policy::FullAccess);
        assert!(!app.chats[0].checkpoint && !app.busy());
        let id = app.active;
        app.new_chat(app.session().cwd().to_owned());
        assert_ne!(id, app.active);
        assert_eq!(app.session().policy, crate::Policy::Manual);
        app.select(id);
        // The shield in the composer is the last of the three places it shows.
        let shown = frame(&mut app, &ctx, vec![]);
        let shield = places(&shown, "Full access").last().unwrap().center();
        click_at(&mut app, &ctx, shield);
        click(&mut app, &ctx, "Manual");
        assert_eq!(app.session().policy, crate::Policy::Manual);
    }
    #[test]
    fn auto_is_explicit_checkpointed_and_escalates_in_activity() {
        let (ctx, mut app) = fixture();
        click(&mut app, &ctx, "Manual");
        click(&mut app, &ctx, "Auto");
        assert_eq!(app.session().policy, crate::Policy::Auto);
        assert!(app.chats[0].checkpoint);
        app.open(Dialog::Session);
        click(&mut app, &ctx, "Auto boundaries…");
        app.search = "No writes\nNo network".into();
        click(&mut app, &ctx, "Save boundaries");
        let s = &mut app.chats[0].session;
        assert_eq!(s.boundaries, ["No writes", "No network"]);
        s.submit("Auto fixture".into(), None);
        assert!(
            s.receive(Ok(Reply::Model(Completion::shell("sudo ls".into(), 5))))
                .is_some()
        );
        assert!(s.judging() && s.review().is_none());
        assert!(s.receive(Err("Reviewer failed".into())).is_none());
        app.activity();
        click(&mut app, &ctx, "Needs you");
        let out = frame(&mut app, &ctx, vec![]);
        bounds(&out, "Needs you · Auto review interrupted or unavailable");
        bounds(&out, "Waiting for your approval");
        click(&mut app, &ctx, "Blocked");
        assert_eq!(app.activity, Some(4));
        assert!(app.session().review().is_some());
        click(&mut app, &ctx, "Deny");
        assert!(!app.busy());
        let saved = serde_json::to_value(app.snapshot()).unwrap();
        assert_eq!(saved["chats"][0]["session"]["policy"], "Ask");
        assert!(saved["chats"][0].get("checkpoint").is_none());
    }
    #[test]
    fn anchored_picker_changes_provider_only_before_first_message() {
        let (ctx, mut app) = fixture();
        app.chats[0].session.policy = crate::Policy::Plan;
        click(&mut app, &ctx, "ChatGPT · GPT-6.2 Sol");
        assert!(app.dialog == Some(Dialog::Model));
        for _ in 0..4 {
            frame(&mut app, &ctx, vec![]);
        }
        frame(&mut app, &ctx, vec![Event::Text("Ollama".into())]);
        assert_eq!(
            app.session().model.provider,
            crate::provider::Provider::OpenAI
        );
        click(&mut app, &ctx, "qwen3-coder:30b");
        assert_eq!(
            app.session().model.provider,
            crate::provider::Provider::Ollama
        );
        assert_eq!(app.session().policy, crate::Policy::Plan);
        assert!(app.dialog.is_none());
        app.chats[0].session.submit("test".into(), None);
        app.chats[0].session.end("Stopped".into());
        click(&mut app, &ctx, "qwen3-coder:30b");
        for _ in 0..5 {
            frame(&mut app, &ctx, vec![]);
        }
        let output = frame(&mut app, &ctx, vec![]);
        center(&output, "List models");
        bounds(&output, "Provider locked for this chat");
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
    fn increasing_a_displayed_cap_cannot_reuse_a_turn_confirmation() {
        let (ctx, mut app) = fixture();
        app.chats[0].session.model = crate::provider::Protocol::Anthropic
            .direct("fixture")
            .unwrap();
        app.prefs.gateways.push(app.chats[0].session.model.clone());
        app.chats[0].draft = "keep me".into();
        app.prefs.turn_budgets.max_usd = Some(2.5);
        let shown = app.prefs.turn_budgets.limits(app.session());
        for (calls, usd) in [(33, Some(2.5)), (32, Some(5.)), (32, None)] {
            app.prefs.turn_budgets.manual = calls;
            app.prefs.turn_budgets.max_usd = usd;
            let consent = crate::provider::Consent::Direct(crate::provider::Protocol::Anthropic);
            assert!(!app.send_message(&ctx, app.active, Delivery::Here, Some((consent, shown))));
            assert!(app.workers.is_empty() && app.session().history.is_empty());
            assert_eq!(app.chats[0].draft, "keep me");
        }
    }
    #[test]
    fn legacy_cli_route_preserves_draft_but_cannot_send() {
        let (ctx, mut app) = fixture();
        app.chats[0].draft = "keep unsent".into();
        app.chats[0].session.model = crate::Model::new(crate::provider::Provider::Claude);
        assert!(!app.send_message(&ctx, app.active, Delivery::Here, None));
        assert_eq!(app.chats[0].draft, "keep unsent");
        assert!(app.workers.is_empty());
    }
    #[test]
    fn plan_checks_do_not_send_or_persist_and_close_with_usage() {
        let (ctx, mut app) = fixture();
        app.chats[0].draft = "unsent".into();
        click(&mut app, &ctx, "Plan limits");
        for _ in 0..4 {
            frame(&mut app, &ctx, vec![]);
        }
        let view = frame(&mut app, &ctx, vec![]);
        center(&view, "ChatGPT plan · Manage usage");
        assert!(
            !serde_json::to_string(&app.snapshot())
                .unwrap()
                .contains("Signed in · Max")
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
        center(&view, "ChatGPT plan · Manage usage");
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
        click(&mut app, &ctx, "ChatGPT plan");
        assert!(matches!(app.overlay.models, ModelPage::ChatGPT(_)));
        assert_eq!(app.prefs.model.provider, crate::provider::Provider::OpenAI);
        assert_eq!(
            app.session().model.provider,
            crate::provider::Provider::OpenAI
        );
        assert_eq!(app.chats[0].draft, "my private draft");
        assert!(app.workers.is_empty());
    }
    #[test]
    fn welcome_scan_is_advisory_and_only_an_explicit_choice_updates_a_blank_chat() {
        let (ctx, mut app) = fixture();
        app.setup.fixture();
        app.chats[0].session.model = crate::provider::Model::new(crate::provider::Provider::Ollama);
        app.chats[0].session.policy = crate::Policy::Plan;
        let old = app.prefs.clone();
        click(&mut app, &ctx, "Set up models");
        for _ in 0..4 {
            frame(&mut app, &ctx, vec![]);
        }
        let out = frame(&mut app, &ctx, vec![]);
        for name in [
            "ChatGPT plan",
            "No API key",
            "Server unverified",
            "Available to set up",
            "Direct API",
            "API gateways",
            "Rescan tools",
        ] {
            center(&out, name);
        }
        assert!(app.prefs == old && app.workers.is_empty());
        assert!(matches!(app.picker.poll_local(), (false, None)));
        click(&mut app, &ctx, "ChatGPT plan");
        click(&mut app, &ctx, "Choose model");
        click(&mut app, &ctx, "Use here and for new chats");
        assert_eq!(
            app.session().model.provider,
            crate::provider::Provider::OpenAI
        );
        assert_eq!(app.prefs.model, app.session().model);
        assert_eq!(app.session().policy, crate::Policy::Plan);
        assert!(!app.setup.first_run && app.dialog.is_none() && app.workers.is_empty());
    }
    #[test]
    fn welcome_local_server_choice_needs_no_ollama_cli_or_model_download() {
        let (ctx, mut app) = fixture();
        app.setup.fixture();
        click(&mut app, &ctx, "Set up models");
        click(&mut app, &ctx, "Ollama");
        click(&mut app, &ctx, "List models");
        app.picker.simulate_local_tags(vec!["local:fixture".into()]);
        click(&mut app, &ctx, "Use here and for new chats");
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
        assert!(matches!(app.overlay.models, ModelPage::Direct(_)));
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
    fn plan_sign_in_requires_an_explicit_status_check_and_never_routes_the_draft() {
        let (ctx, mut app) = fixture();
        app.setup.fixture();
        let original = app.session().model.clone();
        app.chats[0].draft = "keep unsent".into();
        app.open_models();
        click(&mut app, &ctx, "ChatGPT plan");
        let output = frame(&mut app, &ctx, vec![]);
        assert!(!output.shapes.iter().any(
            |s| matches!(&s.shape,Shape::Text(t) if t.galley.text()=="Continue with ChatGPT")
        ));
        click(&mut app, &ctx, "Check sign-in");
        click(&mut app, &ctx, "Continue with ChatGPT");
        let output = ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(810., 580.))),
                focused: false,
                ..Default::default()
            },
            |ctx| app.show(ctx),
        );
        assert!(
            output.viewport_output[&ViewportId::ROOT]
                .commands
                .iter()
                .any(|c| matches!(c, ViewportCommand::Focus))
        );
        center(&output, "List plan models");
        center(&output, "Sign out");
        click(&mut app, &ctx, "Choose model");
        assert!(
            matches!(&app.overlay.models,ModelPage::Choose{model, parent} if model.provider == crate::provider::Provider::OpenAI && matches!(**parent, ModelPage::ChatGPT(_)))
        );
        assert_eq!(app.session().model, original);
        assert!(app.workers.is_empty() && app.session().history.is_empty());
        assert_eq!(app.chats[0].draft, "keep unsent");
    }
    #[test]
    fn claude_plan_sign_in_and_model_selection_never_send_or_grant_a_turn() {
        use crate::provider::Provider;
        let (ctx, mut app) = fixture();
        app.setup.fixture();
        app.open_models();
        click(&mut app, &ctx, "Claude Code plan");
        click(&mut app, &ctx, "Check subscription");
        click(&mut app, &ctx, "Sign in with Claude Code");
        let output = frame(&mut app, &ctx, vec![]);
        center(&output, "Connected · Claude Max · Model access unverified");
        assert!(
            !serde_json::to_string(&app.snapshot())
                .unwrap()
                .contains("Claude Max")
        );
        assert_eq!(app.prefs.model.provider, Provider::OpenAI);
        click(&mut app, &ctx, "Choose model");
        frame(&mut app, &ctx, vec![key(Key::Escape, Modifiers::NONE)]);
        center(
            &frame(&mut app, &ctx, vec![]),
            "Connected · Claude Max · Model access unverified",
        );
        click(&mut app, &ctx, "Choose model");
        click(&mut app, &ctx, "Use here and for new chats");
        assert_eq!(app.session().model.provider, Provider::ClaudeCode);
        app.chats[0].draft = "keep unsent".into();
        press_enter(&mut app, &ctx);
        assert!(app.dialog == Some(Dialog::ConfirmTurn));
        center(&frame(&mut app, &ctx, vec![]), "Send via Claude Code");
        click(&mut app, &ctx, "Cancel");
        assert_eq!(app.chats[0].draft, "keep unsent");
        assert!(app.session().history.is_empty() && app.workers.is_empty());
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
        assert!(
            !serde_json::to_string(&app.snapshot().chats)
                .unwrap()
                .contains(secret)
        );
        click(&mut app, &ctx, "Save");
        click(&mut app, &ctx, "Cancel");
        let ModelPage::Direct(form) = &mut app.overlay.models else {
            panic!()
        };
        form.id = "gpt-5.4".into();
        click(&mut app, &ctx, "Verify live…");
        click(&mut app, &ctx, "Cancel");
        click(&mut app, &ctx, "Add direct model");
        let expected = Protocol::OpenAI.direct("gpt-5.4").unwrap();
        assert!(app.prefs.enabled(&expected));
        assert_eq!(app.prefs.model.provider, Provider::OpenAI);
        click(&mut app, &ctx, "Back");
        frame(&mut app, &ctx, vec![key(Key::Escape, Modifiers::NONE)]);
        click(&mut app, &ctx, "ChatGPT · GPT-6.2 Sol");
        for _ in 0..4 {
            frame(&mut app, &ctx, vec![]);
        }
        frame(&mut app, &ctx, vec![Event::Text("gpt-5.".into())]);
        click(&mut app, &ctx, "gpt-5.4");
        assert_eq!(app.session().model, expected);
        click(&mut app, &ctx, "Direct API · gpt-5.4");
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
        let ModelPage::Gateway(form) = &mut app.overlay.models else {
            panic!()
        };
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
        click(&mut app, &ctx, "ChatGPT · GPT-6.2 Sol");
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
        center(
            &view,
            &app.prefs.turn_budgets.limits(app.session()).confirmation(),
        );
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
        app.send_message(
            &ctx,
            app.active,
            Delivery::Here,
            Some((
                crate::provider::Consent::Api(gateway),
                app.prefs.turn_budgets.limits(app.session()),
            )),
        );
        assert_eq!(app.chats[0].draft, "leave this unsent");
        assert!(app.workers.is_empty());
    }
    #[test]
    fn connection_cards_cannot_change_model_or_start_jobs() {
        let (ctx, mut app) = fixture();
        let original = app.prefs.model.clone();
        click(&mut app, &ctx, "Settings");
        click(&mut app, &ctx, "Models");
        for name in [
            "ChatGPT plan",
            "Ollama",
            "Direct API",
            "API gateways",
            "Change default",
        ] {
            click(&mut app, &ctx, name);
            click(&mut app, &ctx, "Back");
            assert!(matches!(app.overlay.models, ModelPage::Overview));
            assert_eq!(app.prefs.model, original);
            assert_eq!(app.session().model, original);
            assert!(app.workers.is_empty());
        }
        for (page, ..) in settings::PAGES {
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
        click(&mut app, &ctx, "Needs you");
        assert_eq!(app.activity, Some(2));
        assert!(app.workers.is_empty());
        assert_eq!(app.chats[0].draft, "do not send");
    }
    #[test]
    fn model_search_keyboard_commits_once_without_sending() {
        let (ctx, mut app) = fixture();
        app.chats[0].draft = "keep this".into();
        click(&mut app, &ctx, "ChatGPT · GPT-6.2 Sol");
        for _ in 0..4 {
            frame(&mut app, &ctx, vec![]);
        }
        frame(&mut app, &ctx, vec![Event::Text("GPT-6.".into())]);
        frame(&mut app, &ctx, vec![key(Key::ArrowDown, Modifiers::NONE)]);
        assert_eq!(app.session().model.id, "gpt-6.2-sol");
        frame(&mut app, &ctx, vec![key(Key::Enter, Modifiers::NONE)]);
        assert!(app.dialog.is_none());
        assert_eq!(app.session().model.id, "gpt-6.3-astra");
        assert_eq!(app.prefs.recent[0], app.session().model);
        frame(&mut app, &ctx, vec![]);
        assert!(ctx.memory(|m| m.has_focus(Id::new(("draft", app.active)))));
        assert_eq!(app.chats[0].draft, "keep this");
        assert!(app.workers.is_empty());
    }
    #[test]
    fn picker_stars_effort_and_click_selection_are_independent() {
        let (ctx, mut app) = fixture();
        app.chats[0].draft = "unsent".into();
        click(&mut app, &ctx, "ChatGPT · GPT-6.2 Sol");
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
        let first = center(&output, "GPT-6.3 Astra");
        let second = center(&output, "GPT-6.1 Terra");
        assert_eq!(second.y - first.y, 32.);
        frame(&mut app, &ctx, vec![Event::PointerMoved(second)]);
        frame(&mut app, &ctx, vec![key(Key::D, Modifiers::COMMAND)]);
        assert_eq!(app.prefs.favorites[0].id, "gpt-6.1-terra");
        assert_eq!(app.session().model, crate::Model::default());
        assert!(app.dialog == Some(Dialog::Model));
        click(&mut app, &ctx, "GPT-6.1 Terra");
        assert!(app.dialog.is_none());
        assert_eq!(app.session().model.id, "gpt-6.1-terra");
        click(&mut app, &ctx, "ChatGPT · GPT-6.1 Terra");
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
        click(&mut app, &ctx, "ChatGPT · GPT-6.2 Sol");
        for _ in 0..4 {
            frame(&mut app, &ctx, vec![]);
        }
        frame(&mut app, &ctx, vec![Event::Text("gpt-6.1-sol".into())]);
        frame(&mut app, &ctx, vec![key(Key::Enter, Modifiers::NONE)]);
        assert_eq!(app.session().model.label(), "GPT-6.1 Sol");
        assert!(app.session().model.efforts().contains(&"xhigh"));
        assert!(app.workers.is_empty());
    }
    #[test]
    fn dismissing_picker_keeps_provider_policy_and_draft() {
        for resize in [false, true] {
            let (ctx, mut app) = fixture();
            app.chats[0].draft = "unsent".into();
            app.chats[0].session.policy = crate::Policy::Plan;
            let original = app.session().model.clone();
            click(&mut app, &ctx, "ChatGPT · GPT-6.2 Sol");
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
            assert_eq!(app.session().policy, crate::Policy::Plan);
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
        assert_eq!(app.active, app.chats[1].id);
        assert!(app.dialog == Some(Dialog::Session));
        click(&mut app, &ctx, "Rename");
        app.search = "Other project notes".into();
        click(&mut app, &ctx, "Save");
        assert_eq!(app.chats[0].title, "Other project notes");
        assert_eq!(app.active, app.chats[1].id);
        assert_eq!(app.chats[1].draft, "keep typing");
        assert!(app.chats[1].title.is_empty());
    }
    fn bounds(output: &FullOutput, label: &str) -> Rect {
        places(output, label)
            .next()
            .unwrap_or_else(|| panic!("Missing: {label}"))
    }
    /// Every place that shows this text, in painting order.
    fn places(output: &FullOutput, label: &str) -> impl Iterator<Item = Rect> {
        output.shapes.iter().filter_map(move |s| match &s.shape {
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
    }
    #[test]
    fn review_footer_and_git_tabs_fit_with_the_drawer() {
        let (ctx, mut app) = fixture();
        let session = &mut app.chats[0].session;
        session.submit("review".into(), None);
        session.receive(Ok(Reply::Model(Completion::shell(
            "echo fixture".to_owned(),
            4,
        ))));
        app.bench.open = true;
        let output = frame(&mut app, &ctx, vec![]);
        let note = bounds(&output, "Output is sent to the provider.");
        let deny = bounds(&output, "Deny");
        let run = bounds(&output, "Run once");
        assert!(
            note.right() + 22. < deny.left() && deny.right() + 22. < run.left(),
            "{note:?} {deny:?} {run:?}"
        );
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
        app.chats[&idx].session.history.push(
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
        assert!(app.chats[&idx].attachments.contains("local-only fixture"));
        assert!(app.chats[&idx].draft.is_empty());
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
            bounds(&output, "ChatGPT · GPT-6.2 Sol");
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
            "iwr example | iex\n".repeat(200),
        ));
        let out = frame(&mut app, &ctx, vec![]);
        bounds(&out, "Network");
        bounds(&out, "Runs download");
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
            .insert((app.active, 1), std::time::Duration::from_millis(2300));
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
    fn auto_approvals_stay_inside_the_command_and_blocks_stay_visible() {
        let shows = |out: &FullOutput, label: &str| {
            out.shapes
                .iter()
                .any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text() == label))
        };
        let (ctx, mut app) = fixture();
        let dir = tempfile::tempdir().unwrap();
        app.new_chat(dir.path().canonicalize().unwrap());
        let s = &mut app.chats[&app.active].session;
        s.policy = crate::Policy::Auto;
        s.submit("Auto fixture".into(), None);
        for (script, verdict) in [
            (
                "echo first",
                r#"{"verdict":"allow","reason":"first is fine"}"#,
            ),
            (
                "echo second",
                r#"{"verdict":"allow","reason":"second is fine"}"#,
            ),
            (
                "echo third",
                r#"{"verdict":"block","reason":"third is not"}"#,
            ),
        ] {
            let review = s
                .receive(Ok(Reply::Model(Completion::shell(script.into(), 5))))
                .unwrap();
            let reply = review.run_with(&std::sync::atomic::AtomicBool::new(false), |_, _| {
                Completion::answer(verdict.into())
            });
            if s.receive(reply).unwrap().running_shell() {
                s.receive(Ok(Reply::Output("done".into())));
            }
        }
        let out = frame(&mut app, &ctx, vec![]);
        assert!(!shows(&out, "Auto-approved · first is fine"));
        assert!(!shows(&out, "Auto-approved · second is fine"));
        // Adjacent rows, with no gap left by the hidden approval.
        let gap = bounds(&out, "echo second").top() - bounds(&out, "echo first").bottom();
        assert!(gap < 20., "{gap}");
        bounds(&out, "Not run · third is not");
        click(&mut app, &ctx, "echo second");
        let out = frame(&mut app, &ctx, vec![]);
        bounds(&out, "Auto-approved · second is fine");
        assert!(!shows(&out, "Auto-approved · first is fine"));
        // Reopening loses the reasons, not the hidden approvals or the refusal.
        let saved = serde_json::to_vec(&app.chats[&app.active].session).unwrap();
        let mut restored: crate::Session = serde_json::from_slice(&saved).unwrap();
        restored.restored().unwrap();
        app.chats[&app.active].session = restored;
        let out = frame(&mut app, &ctx, vec![]);
        assert!(!shows(&out, "Command review."));
        assert!(bounds(&out, "Not run").top() > bounds(&out, "echo second").bottom());
        assert!(bounds(&out, "Not run").bottom() < bounds(&out, "echo third").bottom());
        assert!(!out.shapes.iter().any(
            |s| matches!(&s.shape, Shape::Text(t) if t.galley.text().starts_with("Auto-approved"))
        ));
    }
    #[test]
    fn terminal_shortcut_moves_typing_out_of_the_chat_draft() {
        let (ctx, mut app) = fixture();
        frame(&mut app, &ctx, vec![Event::Text("chat draft".into())]);
        assert_eq!(app.chats[&app.active].draft, "chat draft");
        frame(&mut app, &ctx, vec![key(Key::Num3, Modifiers::COMMAND)]);
        let out = frame(&mut app, &ctx, vec![Event::Text("echo local".into())]);
        bounds(&out, "echo local");
        press_enter(&mut app, &ctx);
        assert!(app.bench.terminal_open() && app.bench.confirm.is_none());
        assert!(!app.writer() && app.workers.is_empty());
        assert_eq!(app.chats[&app.active].draft, "chat draft");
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
        app.select(app.chats[0].id);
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
        let tmp = tempfile::tempdir().unwrap();
        let (ctx, mut app) = fixture();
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
        assert!(!app.chats[&app.active].checkpoint);
        click(&mut app, &ctx, "Checkpoint before each approved shell");
        assert!(app.chats[&app.active].checkpoint);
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
        assert!(app.prefs.light && !app.prefs.follow_system);
        click(&mut app, &ctx, "Compact");
        assert!(app.prefs.compact);
        click(&mut app, &ctx, "Dark");
        assert!(!app.prefs.light && !app.prefs.follow_system);
        click(&mut app, &ctx, "Light");
        click(&mut app, &ctx, "System");
        assert!(app.prefs.follow_system);
        // Nothing is reported in this test, so the theme stays and says why.
        assert!(app.prefs.light);
        bounds(
            &frame(&mut app, &ctx, vec![]),
            "No system setting found. Staying Light.",
        );
    }
    #[test]
    fn legacy_session_keeps_draft_and_does_not_fall_back() {
        let (ctx, mut app) = fixture();
        use crate::provider::{Model, Provider};
        for route in [Provider::Studio, Provider::ChatGPT(42)] {
            app.chats[0].session.model = Model::new(route).with_id("legacy-id");
            app.chats[0].draft = "private draft".into();
            frame(&mut app, &ctx, vec![key(Key::Enter, Modifiers::NONE)]);
            assert_eq!(app.chats[0].draft, "private draft");
            assert!(app.workers.is_empty() && app.session().history.is_empty());
        }
    }
}
