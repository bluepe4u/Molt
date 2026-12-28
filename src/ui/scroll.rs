//! Keyboard and accessibility support for egui scroll views.
use super::*;
use scroll_area::{ScrollAreaOutput, ScrollSource};

pub(crate) trait NamedScroll {
    fn show_named<R>(
        self,
        ui: &mut Ui,
        name: &str,
        contents: impl FnOnce(&mut Ui) -> R,
    ) -> ScrollAreaOutput<R>;
    /// Follows the end of its contents, as a chat does. A row that the person
    /// opens there stays in view, where egui alone would move past it.
    fn show_following<R>(
        self,
        ui: &mut Ui,
        name: &str,
        id: Id,
        contents: impl FnOnce(&mut Ui) -> R,
    ) -> ScrollAreaOutput<R>;
}
impl NamedScroll for ScrollArea {
    fn show_named<R>(
        self,
        ui: &mut Ui,
        name: &str,
        contents: impl FnOnce(&mut Ui) -> R,
    ) -> ScrollAreaOutput<R> {
        let mut start = Pos2::ZERO;
        let output = self.scroll_source(sources(ui)).show(ui, |ui| {
            start = ui.min_rect().min;
            contents(ui)
        });
        // egui moves a view to its end, or back inside shorter contents, only
        // after drawing it. Without another frame the last lines stay hidden
        // until the next event, such as after a resize.
        let drawn = output.inner_rect.min - start;
        if (output.state.offset - drawn).abs().max_elem() > 0.5 {
            ui.ctx().request_repaint();
        }
        accessible(ui, name, output)
    }
    fn show_following<R>(
        self,
        ui: &mut Ui,
        name: &str,
        id: Id,
        contents: impl FnOnce(&mut Ui) -> R,
    ) -> ScrollAreaOutput<R> {
        let held = ui.data_mut(|d| {
            d.remove_temp::<Opened>(opened());
            d.remove_temp::<f32>(id)
        });
        // One frame elsewhere is enough: only a view at its end follows it.
        let mut area = self.stick_to_bottom(held.is_none());
        if let Some(y) = held {
            area = area.vertical_scroll_offset(y);
        }
        let mut start = 0.;
        let output = area.show_named(ui, name, |ui| {
            start = ui.min_rect().top();
            contents(ui)
        });
        if let Some((top, bottom)) = ui.data_mut(|d| d.remove_temp::<Opened>(opened())).flatten() {
            let view = output.inner_rect;
            let drawn = view.top() - start;
            if top - (output.state.offset.y - drawn) < view.top() - 0.5 {
                // At the new end the row is gone. Go only as far down as what
                // it shows, and not past the row itself.
                let down = (bottom - view.bottom()).min(top - view.top()).max(0.);
                let y = drawn + down;
                ui.data_mut(|d| d.insert_temp(id, y));
                ui.ctx().request_repaint();
            }
        }
        output
    }
}

/// Top and bottom of a row that opened in this frame, with what it shows.
type Opened = Option<(f32, f32)>;
fn opened() -> Id {
    Id::new("opened-row")
}
/// The person opened a row that begins at `top`.
pub(crate) fn row_opened(ui: &Ui, top: f32) {
    ui.data_mut(|d| d.insert_temp::<Opened>(opened(), Some((top, top))));
}
/// What a row shows ends here. Does nothing unless it opened in this frame.
pub(crate) fn row_ends(ui: &Ui) {
    let end = ui.min_rect().bottom();
    ui.data_mut(|d| {
        if let Some((_, bottom)) = d.get_temp_mut_or_default::<Opened>(opened()) {
            *bottom = bottom.max(end);
        }
    });
}

// egui's drag background is a separate focusable widget *before* the
// contents. On desktop leave dragging to the scrollbar and text selection.
pub(crate) fn sources(ui: &Ui) -> ScrollSource {
    ScrollSource {
        drag: ui.input(|i| i.has_touch_screen()),
        ..ScrollSource::ALL
    }
}

pub(crate) fn accessible<R>(
    ui: &Ui,
    name: &str,
    mut output: ScrollAreaOutput<R>,
) -> ScrollAreaOutput<R> {
    // egui 0.33 registers these IDs in ScrollArea::begin/end but returns
    // only the parent ID. Annotate the original widgets, not extra stops.
    for (id, axis) in [
        (output.id.with("area"), 1),
        (output.id.with(1usize), 1),
        (output.id.with(0usize), 0),
    ] {
        let Some(hit) = ui.ctx().read_response(id) else {
            continue;
        };
        let horizontal = axis == 0;
        ui.ctx().accesskit_node_builder(id, |node| {
            node.set_role(if hit.sense.senses_click() {
                accesskit::Role::ScrollBar
            } else {
                accesskit::Role::ScrollView
            });
            node.set_label(if horizontal {
                format!("Scroll {name} horizontally")
            } else {
                format!("Scroll {name}")
            });
        });
        if !hit.has_focus() {
            continue;
        }
        ui.painter().rect_stroke(
            output.inner_rect,
            4.,
            Stroke::new(1.5_f32, colors(!ui.visuals().dark_mode).accent),
            StrokeKind::Inside,
        );
        let page = output.inner_rect.size()[axis];
        let max = (output.content_size[axis] - page).max(0.);
        let (back, forward) = if horizontal {
            (Key::ArrowLeft, Key::ArrowRight)
        } else {
            (Key::ArrowUp, Key::ArrowDown)
        };
        let change = ui.input_mut(|i| {
            [
                (back, -32.),
                (forward, 32.),
                (Key::PageUp, -page),
                (Key::PageDown, page),
                (Key::Home, -max),
                (Key::End, max),
            ]
            .into_iter()
            .find(|(key, _)| i.consume_key(Modifiers::NONE, *key))
        });
        if let Some((_, delta)) = change {
            ui.memory_mut(|m| m.move_focus(FocusDirection::None));
            output.state.offset[axis] = (output.state.offset[axis] + delta).clamp(0., max);
            output.state.store(ui.ctx(), output.id);
            ui.ctx().request_repaint();
        }
    }
    output
}
