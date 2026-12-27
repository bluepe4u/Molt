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
