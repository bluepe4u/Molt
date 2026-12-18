//! Small, display-only subset for assistant prose. No HTML, fetching or actions.
use super::*;
use eframe::egui::text::LayoutJob;

fn inline(line: &str, size: f32, c: Palette) -> LayoutJob {
    let mut job = LayoutJob::default();
    let mut rest = line;
    let plain = TextFormat::simple(FontId::proportional(size), c.ink);
    while !rest.is_empty() {
        let Some(pos) = rest.find(['*', '`']) else {
            job.append(rest, 0., plain.clone());
            break;
        };
        job.append(&rest[..pos], 0., plain.clone());
        rest = &rest[pos..];
        let marker = if rest.starts_with("**") {
            "**"
        } else if rest.starts_with('`') {
            "`"
        } else {
            job.append("*", 0., plain.clone());
            rest = &rest[1..];
            continue;
        };
        let body = &rest[marker.len()..];
        let Some((part, next)) = body.split_once(marker) else {
            job.append(rest, 0., plain.clone());
            break;
        };
        let format = if marker == "`" {
            TextFormat {
                background: c.hover,
                ..TextFormat::simple(FontId::monospace(size - 1.), c.ink)
            }
        } else {
            TextFormat::simple(bold(size), c.ink)
        };
        job.append(part, 0., format);
        rest = next;
    }
    job
}
fn table_cells(line: &str) -> Option<Vec<&str>> {
    let inner = line.trim().strip_prefix('|')?.strip_suffix('|')?;
    let parts = inner.split('|').map(str::trim).take(7).collect::<Vec<_>>();
    (2..=6).contains(&parts.len()).then_some(parts)
}
fn table_start(header: &str, separator: &str) -> Option<usize> {
    let cells = table_cells(header)?;
    let under = table_cells(separator)?;
    (cells.len() == under.len()
        && under.iter().all(|s| {
            let dashes = s.trim_matches(':');
            dashes.len() >= 3 && dashes.bytes().all(|b| b == b'-')
        }))
    .then_some(cells.len())
}
pub(super) fn show(ui: &mut Ui, body: &str, size: f32, c: Palette) {
    // Keep pathological responses from creating unbounded numbers of widgets.
    if body.len() > 65_536 || body.lines().take(801).count() > 800 {
        ui.add(
            Label::new(RichText::new(body).size(size))
                .wrap()
                .selectable(true),
        );
        return;
    }
    let mut lines = body.lines().peekable();
    while let Some(line) = lines.next() {
        if let Some(language) = line.strip_prefix("```") {
            let code = lines
                .by_ref()
                .take_while(|s| s.trim() != "```")
                .collect::<Vec<_>>()
                .join("\n");
            Frame::new()
                .fill(c.side)
                .stroke(Stroke::new(1_f32, c.edge))
                .corner_radius(11.)
                .inner_margin(12.)
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.weak(shorten(language, 24));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.small_button("Copy code").clicked() {
                                ui.ctx().copy_text(code.clone());
                            }
                        });
                    });
                    ui.add(
                        Label::new(RichText::new(&code).monospace().size(size - 1.))
                            .wrap()
                            .selectable(true),
                    );
                });
        } else if let Some(n) = lines.peek().and_then(|next| table_start(line, next)) {
            lines.next();
            let mut current = line;
            let mut heading = true;
            loop {
                let cells = table_cells(current).unwrap();
                ui.columns(n, |cols| {
                    for (column, cell) in cols.iter_mut().zip(cells) {
                        if heading {
                            column.label(RichText::new(cell).font(bold(size - 1.)).color(c.muted));
                        } else {
                            column.add(
                                Label::new(inline(cell, size - 1., c))
                                    .selectable(true)
                                    .wrap(),
                            );
                        }
                    }
                });
                ui.separator();
                heading = false;
                let Some(next) =
                    lines.next_if(|s| table_cells(s).is_some_and(|cells| cells.len() == n))
                else {
                    break;
                };
                current = next;
            }
        } else if line.trim().is_empty() {
            ui.add_space(4.);
        } else if line == "---" {
            ui.separator();
        } else if let Some((marks, label)) = line.split_once(' ')
            && matches!(marks, "#" | "##" | "###" | "####")
        {
            ui.add_space(5.);
            ui.add(
                Label::new(RichText::new(label).font(bold(size + 4.)))
                    .wrap()
                    .selectable(true),
            );
        } else if let Some(bullet) = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")) {
            ui.horizontal_top(|ui| {
                ui.label(" • ");
                ui.add(Label::new(inline(bullet, size, c)).selectable(true).wrap());
            });
        } else {
            ui.add(Label::new(inline(line, size, c)).selectable(true).wrap());
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn prose_formatting_preserves_code_literals() {
        let c = colors(false);
        assert_eq!(
            inline("A **word** and `**literal**`", 14., c).text,
            "A word and **literal**"
        );
        assert_eq!(table_start("| A | B |", "| --- | ---: |"), Some(2));
        assert_eq!(table_start("| A | B |", "| 1 | 2 |"), None);
    }
}
