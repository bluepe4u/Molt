//! Display-only presentation of a Git patch. All hunk decisions continue to
//! use the original text and absolute line offset, never the rendered rows.
use super::{Action, changes};
use crate::art;
use crate::ui::scroll::NamedScroll;
use eframe::egui::*;

#[derive(Default)]
struct Numbers {
    old: usize,
    new: usize,
}
impl Numbers {
    fn header(line: &str) -> Option<Self> {
        let (old, rest) = line.strip_prefix("@@ -")?.split_once(" +")?;
        let (new, _) = rest.split_once(" @@")?;
        let start = |s: &str| s.split(',').next()?.parse().ok();
        Some(Self {
            old: start(old)?,
            new: start(new)?,
        })
    }
    fn advance(&mut self, line: &str) -> Option<usize> {
        let (old, new) = (self.old, self.new);
        match line.as_bytes().first()? {
            b'-' => self.old = old.saturating_add(1),
            b'+' => self.new = new.saturating_add(1),
            b' ' => {
                self.old = old.saturating_add(1);
                self.new = new.saturating_add(1);
            }
            _ => return None, // e.g. the no-newline marker
        }
        Some(if line.starts_with('-') { old } else { new })
    }
}

fn tones(dark: bool) -> (Color32, Color32) {
    if dark {
        (
            Color32::from_rgb(118, 205, 150),
            Color32::from_rgb(242, 133, 130),
        )
    } else {
        (
            Color32::from_rgb(13, 101, 61),
            Color32::from_rgb(166, 40, 44),
        )
    }
}

pub(super) fn show(
    ui: &mut Ui,
    text: &str,
    staged: bool,
    blocked: bool,
    confirm: &mut Option<Action>,
) {
    if text.is_empty() {
        return;
    }
    let lines: Vec<_> = text.lines().collect();
    let hunks = changes::hunks(text);
    let mut start = 0;
    for end in (1..lines.len())
        .filter(|&i| lines[i].starts_with("diff "))
        .chain([lines.len()])
    {
        let file = &lines[start..end];
        let head = file
            .iter()
            .position(|s| Numbers::header(s).is_some())
            .unwrap_or(file.len());
        ui.push_id(("patch", staged, start, file[0]), |ui| {
            let c = art::colors(!ui.visuals().dark_mode);
            Frame::new()
                .stroke(Stroke::new(1_f32, c.edge))
                .corner_radius(8)
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = 0.;
                    if head == 0 || head == file.len() {
                        // Keep binary, mode-only, combined and unfamiliar diffs literal.
                        ui.add(
                            Label::new(RichText::new(file.join("\n")).monospace().size(12.))
                                .selectable(true)
                                .wrap(),
                        );
                        return;
                    }
                    file_header(ui, &file[..head], &file[head..]);
                    let mut at = head;
                    while at < file.len() {
                        let row = start + at;
                        let end = (at + 1..file.len())
                            .find(|&i| Numbers::header(file[i]).is_some())
                            .unwrap_or(file.len());
                        ui.push_id(row, |ui| {
                            let eligible = hunks.binary_search(&row).is_ok();
                            if hunk_header(ui, file[at], staged, eligible, blocked) {
                                *confirm =
                                    changes::Hunk::select(text, row, staged).map(Action::Hunk);
                            }
                            code(ui, &file[at..end]);
                        });
                        at = end;
                    }
                });
        });
        start = end;
    }
}

fn left_label(ui: &mut Ui, text: RichText, full: &str, width: f32) {
    ui.allocate_ui_with_layout(
        vec2(width, 22.),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.add(Label::new(text).truncate().selectable(true))
                .on_hover_text(full);
        },
    );
}

fn hunk_header(ui: &mut Ui, header: &str, staged: bool, eligible: bool, blocked: bool) -> bool {
    let c = art::colors(!ui.visuals().dark_mode);
    let mut clicked = false;
    Frame::new()
        .fill(c.side)
        .inner_margin(Margin::symmetric(9, 4))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                let w = ui.available_width() - if eligible { 118. } else { 0. };
                let text = RichText::new(header).monospace().size(11.5).color(c.muted);
                left_label(ui, text, header, w);
                if eligible {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let label = if staged {
                            "Unstage hunk…"
                        } else {
                            "Stage hunk…"
                        };
                        let button = Button::new(RichText::new(label).size(12.)).small();
                        clicked = ui.add_enabled(!blocked, button).clicked();
                    });
                }
            });
        });
    clicked
}

fn code(ui: &mut Ui, lines: &[&str]) {
    let c = art::colors(!ui.visuals().dark_mode);
    let mut numbers = Numbers::header(lines[0]).unwrap();
    let (plus, minus) = tones(ui.visuals().dark_mode);
    let width = ui.available_width();
    ScrollArea::horizontal()
        .auto_shrink([false, true])
        .show_named(ui, "diff", |ui| {
            for &line in &lines[1..] {
                let number = numbers.advance(line);
                let shade = match line.as_bytes().first() {
                    Some(b'+') => plus,
                    Some(b'-') => minus,
                    _ => Color32::TRANSPARENT,
                };
                Frame::new()
                    .fill(shade.gamma_multiply(0.13))
                    .inner_margin(Margin::symmetric(6, 2))
                    .show(ui, |ui| {
                        ui.set_min_width(width - 12.);
                        ui.spacing_mut().interact_size.y = 15.;
                        ui.horizontal(|ui| {
                            let (r, _) = ui.allocate_exact_size(vec2(38., 15.), Sense::hover());
                            if let Some(n) = number {
                                ui.painter().text(
                                    r.right_center(),
                                    Align2::RIGHT_CENTER,
                                    n,
                                    FontId::monospace(11.),
                                    c.faint,
                                );
                            }
                            let source = RichText::new(line).monospace().size(12.).color(c.ink);
                            ui.add(Label::new(source).extend().selectable(true));
                        });
                    });
            }
        });
}

fn file_header(ui: &mut Ui, header: &[&str], body: &[&str]) {
    let (plus, minus) = tones(ui.visuals().dark_mode);
    let count = |sign: char| body.iter().filter(|l| l.starts_with(sign)).count();
    let path = header
        .iter()
        .find_map(|s| s.strip_prefix("+++ b/"))
        .or_else(|| header.iter().find_map(|s| s.strip_prefix("--- a/")))
        .unwrap_or(header[0]);
    let id = ui.id().with("details");
    let open = ui.data(|d| d.get_temp::<bool>(id).unwrap_or_default());
    Frame::new()
        .inner_margin(Margin::symmetric(8, 4))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                if crate::ui::panels::tool(
                    ui,
                    if open {
                        art::Icon::Down
                    } else {
                        art::Icon::Right
                    },
                    "Toggle patch metadata",
                ) {
                    ui.data_mut(|d| d.insert_temp(id, !open));
                }
                let width = ui.available_width() - 102.;
                left_label(ui, RichText::new(path).monospace().size(12.5), path, width);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("−{}", count('-')))
                            .size(12.)
                            .color(minus),
                    );
                    ui.label(
                        RichText::new(format!("+{}", count('+')))
                            .size(12.)
                            .color(plus),
                    );
                });
            });
            if open {
                ui.add(
                    Label::new(
                        RichText::new(header.join("\n"))
                            .monospace()
                            .size(11.5)
                            .weak(),
                    )
                    .wrap()
                    .selectable(true),
                );
            }
        });
}

#[cfg(test)]
#[test]
fn numbers_follow_the_old_side_for_deletions_and_new_side_for_context() {
    let mut n = Numbers::header("@@ -8,2 +10,3 @@ fn sample()").unwrap();
    for (s, want) in [
        ("-old", Some(8)),
        ("+new", Some(10)),
        ("\\ No newline at end of file", None),
        ("+++ content", Some(11)),
        (" same", Some(12)),
    ] {
        assert_eq!(n.advance(s), want);
    }
    assert_eq!(Numbers::header("@@ -0,0 +1 @@").unwrap().new, 1);
    assert!(Numbers::header("@@@ -2 -1 +2 @@@").is_none());
}
