//! Desktop geometry in logical points. Keep the user's sidebar choice independent
//! of the room left by the drawer, so growing the window restores navigation.
use super::*;

pub(super) const FOLLOWUP_HEIGHT: f32 = 36.;
pub(super) const DRAWER_FRACTION: f32 = 0.42;

pub(super) fn sidebar_width(width: f32, drawer: bool, preference: Option<bool>) -> f32 {
    // Automatic layout leaves a 600 pt card plus both 32 pt gutters. A
    // deliberate Show still fits at minimum size when the drawer is closed.
    if preference == Some(false) || (preference.is_none() && !drawer && width < 600. + 64. + 220.) {
        return 0.;
    }
    let remaining = if drawer {
        width * (1. - DRAWER_FRACTION)
    } else {
        width
    };
    let width = (width * 0.23).clamp(220., 264.).min(remaining - 510.);
    if width < 220. { 0. } else { width.floor() }
}

// Explicit margins keep the measurement and TextEdit's actual wrap width in sync.
pub(super) const EDITOR_INSET: Margin = Margin {
    left: 16,
    right: 16,
    top: 16,
    bottom: 46,
};
pub(super) const TEXT_MARGIN: Margin = Margin::symmetric(0, 3);

pub(super) fn draft_font(size: u8) -> FontId {
    FontId::proportional(size as f32 + 0.5)
}

pub(super) fn draft_height(ui: &Ui, text: &str, size: u8, width: f32, height: f32) -> f32 {
    let font = draft_font(size);
    let wrap = width - EDITOR_INSET.sum().x - TEXT_MARGIN.sum().x;
    let row = ui.fonts_mut(|fonts| fonts.row_height(&font));
    let measured = ui
        .painter()
        .layout(text.to_owned(), font, ui.visuals().text_color(), wrap)
        .size()
        .y;
    // Leave room for the transcript on shorter displays. Don't stop mid-line.
    let rows = (height * 0.21 / row).floor().clamp(4., 9.);
    EDITOR_INSET.sum().y + TEXT_MARGIN.sum().y + measured.clamp(row.max(26.), row * rows).ceil()
}

/// Prefer the distinguishing suffix of paths and branch names to an unbroken
/// common prefix. This is display-only; callers retain the original for actions,
/// accessible labels and tooltips. Use actual glyph positions, not byte counts.
pub(crate) fn name_galley(
    p: &Painter,
    label: &str,
    width: f32,
    font: FontId,
    color: Color32,
) -> std::sync::Arc<Galley> {
    let label = label.lines().next().unwrap_or_default();
    let full = p.layout_no_wrap(label.into(), font.clone(), color);
    if full.size().x <= width {
        return full;
    }
    let dots = p.layout_no_wrap("…".into(), font.clone(), color).size().x;
    let available = (width - dots - 2.).max(0.);
    let glyphs = &full.rows[0].glyphs;
    // Keep a short namespace (feature/, team-, …) intact where possible.
    // Spend unused prefix space on the identifying end, not a second ellipsis.
    let head = if width < 80. {
        0.
    } else {
        glyphs
            .iter()
            .find(|g| matches!(g.chr, '/' | '-' | '_'))
            .map(|g| g.pos.x + g.advance_width)
            .filter(|w| *w >= available * 0.22 && *w <= available * 0.48)
            .unwrap_or(available * 0.38)
    };
    let end = glyphs.partition_point(|g| g.pos.x + g.advance_width <= head);
    let mut out: String = glyphs[..end].iter().map(|g| g.chr).collect();
    out.push('…');
    let used = glyphs[..end]
        .last()
        .map_or(0., |g| g.pos.x + g.advance_width);
    let suffix = glyphs.partition_point(|g| g.pos.x < full.size().x - (available - used));
    out.extend(glyphs[suffix..].iter().map(|g| g.chr));
    let mut job = text::LayoutJob::simple_singleline(out, font, color);
    job.wrap = text::TextWrapping::truncate_at_width(width.max(0.));
    p.layout_job(job)
}

pub(crate) fn name_line(
    p: &Painter,
    at: Pos2,
    width: f32,
    label: &str,
    font: FontId,
    color: Color32,
) {
    let g = name_galley(p, label, width, font, color);
    p.galley(at - vec2(0., g.size().y * 0.5), g, color);
}

/// Pointer and keyboard users can both inspect the original, unabridged value.
pub(super) fn disclose(hit: Response, full: &str) -> Response {
    if hit.has_focus() && !hit.hovered() {
        hit.show_tooltip_ui(|ui| {
            ui.set_max_width(380.);
            ui.add(Label::new(full).wrap());
        });
        hit
    } else {
        hit.on_hover_text(full)
    }
}
