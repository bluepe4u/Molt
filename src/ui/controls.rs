//! Shared desktop form controls. Scope form metrics to the content pane so the
//! composer, anchored menus and command review retain their own hit targets.
use super::*;

pub(super) fn palette(ui: &Ui) -> Palette {
    colors(!ui.visuals().dark_mode)
}

pub(super) fn form_style(ui: &mut Ui) {
    ui.style_mut()
        .text_styles
        .insert(TextStyle::Small, FontId::proportional(type_scale::CAPTION));
    let spacing = ui.spacing_mut();
    spacing.item_spacing = Vec2::splat(gap::SM);
    spacing.interact_size.y = gap::CONTROL;
    spacing.button_padding = vec2(10., gap::XS);
}

pub(super) fn section(ui: &mut Ui, title: &str) {
    ui.add_space(gap::MD);
    ui.label(RichText::new(title).size(type_scale::LABEL));
}

pub(super) fn back_header(ui: &mut Ui, title: &str) -> bool {
    ui.horizontal(|ui| {
        ui.label(RichText::new(title).size(type_scale::LABEL));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.button("Back").clicked()
        })
        .inner
    })
    .inner
}

pub(super) fn group(ui: &mut Ui, body: impl FnOnce(&mut Ui)) {
    let c = palette(ui);
    Frame::new()
        .fill(c.side)
        .corner_radius(12.)
        .stroke(Stroke::new(1_f32, c.edge))
        .inner_margin(Margin::symmetric(gap::LG as i8, gap::XS as i8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.;
            body(ui);
        });
}

/// Let the trailing widget take its natural width before laying out the copy.
/// Use labels rather than painter text so the descriptions are accessible too.
pub(super) fn setting(ui: &mut Ui, title: &str, desc: &str, control: impl FnOnce(&mut Ui)) {
    let c = palette(ui);
    let height = if desc.is_empty() { 44. } else { 68. };
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    if r.top() > ui.max_rect().top() + 1. {
        ui.painter()
            .hline(r.x_range(), r.top(), Stroke::new(1_f32, c.edge));
    }
    let mut options = ui.new_child(
        UiBuilder::new()
            .max_rect(r)
            .layout(Layout::right_to_left(Align::Center)),
    );
    control(&mut options);
    let width = (options.min_rect().left() - r.left() - gap::LG).max(1.);
    let mut heading = text::LayoutJob::simple_singleline(
        title.into(),
        FontId::proportional(type_scale::LABEL),
        c.ink,
    );
    heading.wrap = text::TextWrapping::truncate_at_width(width);
    let heading = ui.painter().layout_job(heading);
    let note = (!desc.is_empty()).then(|| {
        let mut job = text::LayoutJob::simple(
            desc.into(),
            FontId::proportional(type_scale::CAPTION),
            c.muted,
            width,
        );
        job.wrap.max_rows = 2;
        ui.painter().layout_job(job)
    });
    let h = heading.size().y + note.as_ref().map_or(0., |n| gap::XS + n.size().y);
    let mut copy = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(
        r.left_center() - vec2(0., h / 2.),
        vec2(width, h),
    )));
    copy.spacing_mut().item_spacing.y = gap::XS;
    copy.label(heading);
    if let Some(note) = note {
        copy.label(note);
    }
}

pub(super) fn switch(ui: &mut Ui, title: &str, on: &mut bool) {
    let c = palette(ui);
    let (r, mut hit) = ui.allocate_exact_size(vec2(40., gap::CONTROL), Sense::click());
    if hit.clicked() {
        *on = !*on;
        hit.mark_changed();
    }
    hit.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, hit.enabled(), *on, title));
    let track = r.shrink2(vec2(3., 6.));
    let fill = if *on { c.accent } else { c.hover };
    let edge = if hit.hovered() {
        c.ink
    } else if *on {
        fill
    } else {
        c.faint
    };
    ui.painter().rect(
        track,
        11.,
        fill,
        Stroke::new(1_f32, edge),
        StrokeKind::Inside,
    );
    ui.painter().circle_filled(
        track.center() + vec2(if *on { 8. } else { -8. }, 0.),
        6.,
        if *on { c.bg } else { c.muted },
    );
    focus_ring(ui, &hit);
    hit.on_hover_cursor(CursorIcon::PointingHand);
}

pub(super) fn empty(ui: &mut Ui, glyph: Icon, title: &str, hint: &str) {
    group(ui, |ui| {
        ui.add_space(gap::XL);
        panels::empty_state(ui, glyph, title, hint);
        ui.add_space(gap::XL);
    });
}

/// Static feedback: workers already wake the UI when a result arrives.
pub(super) enum Feedback {
    Loading,
    Unavailable,
    Error,
    Status,
}
impl Feedback {
    pub(super) fn result(ui: &mut Ui, result: &Result<String, String>) {
        match result {
            Ok(text) => Self::Status.show(ui, text),
            Err(text) => Self::Error.show(ui, text),
        }
    }
    pub(super) fn show(self, ui: &mut Ui, message: &str) {
        let c = palette(ui);
        let (label, color) = match self {
            Self::Loading => ("In progress: ", c.ink),
            Self::Unavailable => ("Unavailable: ", c.muted),
            Self::Error => ("Error: ", c.accent),
            Self::Status => ("Status: ", c.ink),
        };
        let mut job = text::LayoutJob::default();
        job.append(
            label,
            0.,
            TextFormat::simple(FontId::proportional(type_scale::BODY), color),
        );
        job.append(
            message,
            0.,
            TextFormat::simple(FontId::proportional(type_scale::BODY), c.muted),
        );
        ui.add(Label::new(job).wrap().selectable(true));
    }
}
