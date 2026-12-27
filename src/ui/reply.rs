//! Small, display-only subset for assistant prose. No HTML, fetching or actions.
use super::*;
use eframe::egui::text::LayoutJob;

/// Candidate labels only. A person's click opens the ordinary bounded file
/// preview. Never inspect the filesystem just to render a chat or a stream.
pub(super) fn references(text: &str) -> Vec<&str> {
    let mut paths = Vec::new();
    let mut fenced = false;
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
            continue;
        }
        if fenced {
            continue;
        }
        let mut rest = line;
        while let Some((_, tail)) = rest.split_once('`')
            && let Some((path, after)) = tail.split_once('`')
        {
            rest = after;
            if path.len() <= 160
                && !paths.contains(&path)
                && matches!(
                    crate::files::Inspect::parse(&format!("cat {path}")),
                    Some(crate::files::Inspect::Read(_))
                )
            {
                paths.push(path);
                if paths.len() == 4 {
                    return paths;
                }
            }
        }
    }
    paths
}

/// Models add U+FE0F to ask for a color emoji. No bundled font has a glyph for it,
/// so prose leaves it out instead of drawing an empty box. Code, output and every
/// review keep showing the box: there a character without a glyph must stand out.
fn prose(text: &str) -> String {
    text.replace('\u{fe0f}', "")
}

fn inline(line: &str, size: f32, c: Palette) -> LayoutJob {
    let mut job = LayoutJob::default();
    let mut rest = line;
    let plain = TextFormat::simple(FontId::proportional(size), c.ink);
    while !rest.is_empty() {
        let Some(pos) = rest.find(['*', '`']) else {
            job.append(&prose(rest), 0., plain.clone());
            break;
        };
        job.append(&prose(&rest[..pos]), 0., plain.clone());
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
            job.append(&prose(rest), 0., plain.clone());
            break;
        };
        if marker == "`" {
            let code = TextFormat {
                background: c.hover,
                ..TextFormat::simple(FontId::monospace(size - 1.), c.ink)
            };
            job.append(part, 0., code);
        } else {
            job.append(&prose(part), 0., TextFormat::simple(medium(size), c.ink));
        }
        rest = next;
    }
    for section in &mut job.sections {
        section.format.line_height = Some(leading(size));
    }
    job
}

pub(super) fn leading(size: f32) -> f32 {
    (size * 1.5).round()
}

// Lightweight lexical accents, not a parser. All sections reference the
// original text; copy uses the source, not rendered labels or styling.
fn code_job(code: &str, language: &str, size: f32, c: Palette) -> LayoutJob {
    let mut job = LayoutJob::default();
    let plain = TextFormat::simple(FontId::monospace(size), c.ink);
    let comment = match language.split_whitespace().next().unwrap_or("") {
        "python" | "py" | "sh" | "bash" | "zsh" | "toml" | "ruby" | "yaml" | "yml"
        | "powershell" => "#",
        "rs" | "rust" | "go" | "js" | "ts" | "jsx" | "tsx" | "typescript" | "javascript" | "c"
        | "cpp" | "java" | "swift" => "//",
        "json" => "\0",
        _ => {
            job.append(code, 0., plain);
            return job;
        }
    };
    let string = if c.bg == colors(false).bg {
        Color32::from_rgb(153, 210, 176)
    } else {
        Color32::from_rgb(30, 113, 79)
    };
    let mut start = 0;
    let mut chars = code.char_indices().peekable();
    while let Some((i, ch)) = chars.next() {
        if job.sections.len() >= 2048 {
            break;
        }
        let (end, color) = if code[i..].starts_with(comment) {
            while chars.next_if(|(_, x)| *x != '\n').is_some() {}
            (chars.peek().map_or(code.len(), |x| x.0), c.muted)
        } else if matches!(ch, '"' | '\'' | '`') {
            let mut escape = false;
            for (_, x) in chars.by_ref() {
                if x == '\n' || (x == ch && !escape) {
                    break;
                }
                escape = x == '\\' && !escape;
            }
            (chars.peek().map_or(code.len(), |x| x.0), string)
        } else if ch.is_ascii_alphanumeric() || ch == '_' {
            while chars
                .next_if(|(_, x)| x.is_ascii_alphanumeric() || *x == '_')
                .is_some()
            {}
            let end = chars.peek().map_or(code.len(), |x| x.0);
            if !ch.is_ascii_digit()
                && !matches!(
                    &code[i..end],
                    "let"
                        | "mut"
                        | "fn"
                        | "def"
                        | "async"
                        | "await"
                        | "return"
                        | "import"
                        | "from"
                        | "use"
                        | "pub"
                        | "struct"
                        | "match"
                        | "impl"
                        | "for"
                        | "in"
                        | "while"
                        | "if"
                        | "else"
                        | "true"
                        | "false"
                        | "null"
                        | "class"
                        | "function"
                        | "const"
                        | "var"
                        | "export"
                        | "echo"
                        | "then"
                        | "fi"
                )
            {
                continue;
            }
            (end, c.accent)
        } else {
            continue;
        };
        if i > start {
            job.append(&code[start..i], 0., plain.clone());
        }
        job.append(
            &code[i..end],
            0.,
            TextFormat {
                color,
                ..plain.clone()
            },
        );
        start = end;
    }
    job.append(&code[start..], 0., plain);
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
/// A one-line command timeline. Use measured width rather than a character
/// count so a long command can never displace the time or disclosure arrow.
pub(super) fn command_row(
    ui: &mut Ui,
    label: &str,
    elapsed: Option<&std::time::Duration>,
    c: Palette,
) -> bool {
    let time = elapsed.map(|t| format!("{:.1}s", t.as_secs_f32()));
    let tips = ["Show command details", "Hide command details"];
    disclosure(ui, label, time.as_deref(), None, tips, c)
}
fn disclosure(
    ui: &mut Ui,
    label: &str,
    note: Option<&str>,
    mark: Option<Icon>,
    tips: [&str; 2],
    c: Palette,
) -> bool {
    let id = ui.id().with("command-open");
    let mut open = ui.data(|d| d.get_temp::<bool>(id).unwrap_or_default());
    let (rect, hit) = ui.allocate_exact_size(vec2(ui.available_width(), 28.), Sense::click());
    let p = ui.painter();
    named_button(ui, &hit, label);
    row_fill(ui, &hit, open);
    if hit
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(tips[usize::from(open)])
        .clicked()
    {
        open = !open;
        ui.data_mut(|d| d.insert_temp(id, open));
        if open {
            scroll::row_opened(ui, rect.top());
        }
    }
    let at = rect.left_center() + vec2(8., 0.);
    if let Some(mark) = mark {
        icon(p, at, mark, c.faint);
    } else {
        p.circle_stroke(at, 4., Stroke::new(1_f32, c.faint));
    }
    icon(
        p,
        rect.right_center() - vec2(11., 0.),
        if open { Icon::Down } else { Icon::Right },
        c.faint,
    );
    let mut right = rect.right() - 26.;
    if let Some(note) = note {
        let note = p.text(
            pos2(right, rect.center().y),
            Align2::RIGHT_CENTER,
            note,
            FontId::proportional(12.),
            c.faint,
        );
        right = note.left() - 12.;
    }
    line(
        p,
        rect.left_center() + vec2(21., 0.),
        right - rect.left() - 21.,
        label,
        FontId::proportional(13.),
        c.muted,
    );
    open
}

/// What the person asks for on a turn's line.
#[derive(Clone, Copy)]
pub(super) enum TurnAsk {
    Recovery,
    Undo,
}
/// What a finished turn changed: one line, with the diff inside it. `partial`
/// means that a command of the turn may have changed more than the diff shows,
/// and `known` that the state before the turn is.
pub(super) fn turn_changes(
    ui: &mut Ui,
    turn: &crate::workbench::Turn,
    partial: bool,
    known: bool,
    height: f32,
    c: Palette,
) -> Option<TurnAsk> {
    let count = |n: usize| format!("{n} file{}", if n == 1 { "" } else { "s" });
    let (n, names) = (turn.files.len(), turn.files.join(", "));
    let label = match (n, turn.undone) {
        (0, _) => "No file changes found".to_owned(),
        (n, undone) if undone == n => format!("Undone · {} · {names}", count(n)),
        (n, undone) if turn.cut => {
            format!("Undo cut off · {undone} of {} undone · {names}", count(n))
        }
        (n, undone) if undone > 0 => format!("{undone} of {} undone · {names}", count(n)),
        (n, _) if turn.created > 0 => {
            format!("{} changed, {} new · {names}", count(n), turn.created)
        }
        (n, _) => format!("{} changed · {names}", count(n)),
    };
    let note = match turn.uncopied.len() {
        // Known, and named below.
        n if n > 0 && known => Some(format!("{n} more without a copy")),
        _ => partial.then(|| "May be incomplete".to_owned()),
    };
    let tips = ["Show what this turn changed", "Hide what this turn changed"];
    if !disclosure(ui, &label, note.as_deref(), Some(Icon::File), tips, c) {
        return None;
    }
    let mut ask = None;
    let weak = |ui: &mut Ui, text: &str| {
        ui.add(Label::new(RichText::new(text).size(12.).color(c.muted)).wrap());
    };
    // Above the scrolling box, so a long diff cannot hide it.
    if n > 0 {
        ui.horizontal(|ui| {
            if known
                && turn.undone < n
                && ui
                    .small_button("Undo this turn…")
                    .on_hover_text("Review which files go back to before this turn")
                    .clicked()
            {
                ask = Some(TurnAsk::Undo);
            }
            if ui
                .small_button("Open Recovery")
                .on_hover_text("Compare or restore files, one command at a time")
                .clicked()
            {
                ask = Some(TurnAsk::Recovery);
            }
        });
        if turn.cut && turn.undone < n {
            weak(
                ui,
                "The undo stopped before it finished, for example because Molt was closed. Undo again to return the rest.",
            );
        }
        if !known {
            weak(
                ui,
                "Undo is not available: Molt has no complete checkpoint for every command of this turn.",
            );
        }
    }
    ScrollArea::vertical()
        .id_salt("turn-changes")
        .max_height(height)
        // At the end of the chat, take new space rather than what little is left.
        .min_scrolled_height(height)
        .show_named(ui, "turn changes", |ui| {
            if partial && turn.uncopied.is_empty() {
                weak(
                    ui,
                    "Some changes may be missing: a command had no complete checkpoint, or newer ones replaced it.",
                );
            }
            turn.show(ui);
            if turn.clipped {
                weak(ui, "Diff shortened. Recovery has the full text of each command’s changes.");
            }
            if !turn.uncopied.is_empty() {
                let names = turn.uncopied.join(", ");
                weak(ui, &format!("Changed without a copy: {names}"));
            }
            weak(
                ui,
                "Text files before and after this turn’s commands. Hidden, private, binary and large files have no copy. Files that Git ignores are not checked. Other edits made while a command ran are included.",
            );
        });
    scroll::row_ends(ui);
    ask
}

// Command text and process output never pass through the prose formatter.
pub(super) fn literal(ui: &mut Ui, name: &str, value: &str, c: Palette) {
    record(ui, name, value, value, c);
}
/// The result under a command row. Redrawn lines of a script show their last
/// state; Copy still gives the saved text. A native read is shown exactly, even
/// when the file looks like a script's result.
pub(super) fn result(ui: &mut Ui, command: &str, value: &str, c: Palette) {
    if command.starts_with("Native read: ") {
        return literal(ui, "Output", value, c);
    }
    record(ui, "Output", value, &crate::live::settled(value), c);
}
fn record(ui: &mut Ui, name: &str, value: &str, shown: &str, c: Palette) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(name).size(12.).color(c.muted));
        if ui.small_button("Copy").clicked() {
            ui.ctx().copy_text(value.to_owned());
        }
    });
    ui.add(
        Label::new(RichText::new(shown).monospace().size(12.5))
            .wrap()
            .selectable(true),
    );
}
fn heading_size(size: f32, level: usize) -> f32 {
    size + match level {
        1 => 5.,
        2 => 3.,
        3 => 1.5,
        _ => 0.5,
    }
}

pub(super) fn show(ui: &mut Ui, body: &str, size: f32, c: Palette) {
    // Keep pathological responses from creating unbounded numbers of widgets.
    if body.len() > 65_536 || body.lines().take(801).count() > 800 {
        ui.add(
            Label::new(
                RichText::new(body)
                    .size(size)
                    .line_height(Some(leading(size))),
            )
            .wrap()
            .selectable(true),
        );
        return;
    }
    let mut lines = body.lines().enumerate().peekable();
    while let Some((line_no, line)) = lines.next() {
        if let Some(language) = line.strip_prefix("```") {
            let code = lines
                .by_ref()
                .map(|(_, s)| s)
                .take_while(|s| s.trim() != "```")
                .collect::<Vec<_>>()
                .join("\n");
            Frame::new()
                .fill(c.side)
                .stroke(Stroke::new(1_f32, c.edge))
                .corner_radius(10.)
                .inner_margin(Margin::symmetric(13, 8))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(shorten(language, 24))
                                .color(c.faint)
                                .size(11.5),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.small_button("Copy code").clicked() {
                                ui.ctx().copy_text(code.clone());
                            }
                        });
                    });
                    ScrollArea::horizontal()
                        .id_salt(("code", line_no))
                        .auto_shrink([false, true])
                        .show_named(ui, "code", |ui| {
                            ui.add(
                                Label::new(code_job(&code, language, size - 1.5, c))
                                    .extend()
                                    .selectable(true),
                            );
                        });
                });
        } else if let Some(n) = lines.peek().and_then(|(_, next)| table_start(line, next)) {
            lines.next();
            let mut current = line;
            let mut heading = true;
            // A short identifier beside a description shouldn't consume
            // half of the reading lane. Keep wider tables evenly spaced.
            let gap = 12.;
            let width = ui.available_width() - gap * (n - 1) as f32;
            let narrow = n == 2
                && matches!(
                    line.trim_matches('|')
                        .split('|')
                        .next()
                        .unwrap_or_default()
                        .trim()
                        .to_ascii_lowercase()
                        .as_str(),
                    "commit" | "id" | "hash" | "sha" | "status"
                );
            let first = if narrow {
                (width * 0.25).clamp(86., 116.)
            } else {
                width / n as f32
            };
            loop {
                let cells = table_cells(current).unwrap();
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for (idx, cell) in cells.into_iter().enumerate() {
                        let w = if idx == 0 {
                            first
                        } else {
                            (width - first) / (n - 1) as f32
                        };
                        ui.allocate_ui_with_layout(
                            vec2(w, 20.),
                            Layout::top_down(Align::Min),
                            |ui| {
                                ui.set_width(w);
                                if heading {
                                    ui.label(
                                        RichText::new(prose(cell)).size(size - 1.).color(c.muted),
                                    );
                                } else {
                                    ui.add(
                                        Label::new(inline(cell, size - 1., c))
                                            .selectable(true)
                                            .wrap(),
                                    );
                                }
                            },
                        );
                    }
                });
                ui.separator();
                heading = false;
                let Some((_, next)) =
                    lines.next_if(|(_, s)| table_cells(s).is_some_and(|cells| cells.len() == n))
                else {
                    break;
                };
                current = next;
            }
        } else if line.trim().is_empty() {
            // A blank paragraph before a heading should not double its top margin.
            while lines.next_if(|(_, next)| next.trim().is_empty()).is_some() {}
            if line_no > 0 && lines.peek().is_some_and(|(_, next)| !next.starts_with('#')) {
                ui.add_space(ui.spacing().item_spacing.y * 2.);
            }
        } else if line == "---" {
            ui.separator();
        } else if let Some((marks, label)) = line.split_once(' ')
            && matches!(marks, "#" | "##" | "###" | "####")
        {
            if line_no > 0 {
                ui.add_space(ui.spacing().item_spacing.y * 2.);
            }
            ui.add(
                Label::new(
                    RichText::new(prose(label)).font(medium(heading_size(size, marks.len()))),
                )
                .wrap()
                .selectable(true),
            );
        } else if let Some(quote) = line.strip_prefix("> ") {
            let r = Frame::new()
                .inner_margin(Margin {
                    left: 14,
                    ..Default::default()
                })
                .show(ui, |ui| {
                    ui.add(
                        Label::new(inline(quote, size, Palette { ink: c.muted, ..c }))
                            .selectable(true)
                            .wrap(),
                    );
                })
                .response
                .rect;
            ui.painter()
                .vline(r.left() + 1., r.y_range(), Stroke::new(2_f32, c.edge));
        } else if let Some(bullet) = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")) {
            ui.horizontal_top(|ui| {
                ui.label(
                    RichText::new(" • ")
                        .size(size)
                        .line_height(Some(leading(size)))
                        .color(c.muted),
                );
                ui.add(Label::new(inline(bullet, size, c)).selectable(true).wrap());
            });
        } else {
            ui.add(Label::new(inline(line, size, c)).selectable(true).wrap());
        }
    }
}
pub(super) fn preview(
    ui: &mut Ui,
    view: &crate::live::Preview,
    shell: bool,
    interrupted: bool,
    size: f32,
    c: Palette,
) {
    if view.empty() {
        return;
    }
    ui.push_id("live", |ui| {
        let progress = !view.progress.is_empty();
        if interrupted {
            self::interrupted(ui, c);
        }
        if progress {
            Frame::new()
                .fill(c.side)
                .stroke(Stroke::new(1_f32, c.edge))
                .corner_radius(8.)
                .inner_margin(Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(16., 16.), Sense::hover());
                        icon(
                            ui.painter(),
                            r.center(),
                            Icon::Activity,
                            if interrupted { c.faint } else { c.accent },
                        );
                        ui.label(
                            RichText::new("Progress · Preview only")
                                .size(12.)
                                .color(c.muted)
                                .strong(),
                        );
                    });
                    // Commentary is literal display text, even if it resembles a proposal.
                    ui.add(
                        Label::new(
                            RichText::new(&view.progress)
                                .color(c.muted)
                                .size((size - 1.).max(12.)),
                        )
                        .selectable(true)
                        .wrap(),
                    );
                    if view.progress_clipped {
                        ui.small("Progress truncated");
                    }
                });
            if !view.text.is_empty() {
                ui.add_space(gap::XS);
                ui.label(
                    RichText::new("Final response · Preview only")
                        .size(12.)
                        .color(c.muted),
                );
            }
        } else if !interrupted {
            let label = if shell {
                "Running · Live output"
            } else {
                "Receiving · Preview only"
            };
            ui.label(RichText::new(label).color(c.muted).size(12.));
        }
        if !view.text.is_empty() {
            // Even a complete-looking JSON script in a delta is never a review.
            if interrupted || view.text.trim_start().starts_with('{') {
                ui.add(
                    Label::new(RichText::new(&view.text).monospace().size(12.))
                        .selectable(true)
                        .wrap(),
                );
            } else {
                show(ui, &view.text, size, c);
            }
        }
        output(ui, view);
    });
}
/// Marks text that arrived before a job ended early.
pub(super) fn interrupted(ui: &mut Ui, c: Palette) {
    ui.label(
        RichText::new("Interrupted · Preview only · Not sent back")
            .color(c.accent)
            .size(12.),
    );
}
/// Literal process output of a script that is running or was interrupted.
pub(super) fn output(ui: &mut Ui, view: &crate::live::Preview) {
    if view.has_output() {
        ui.add(
            Label::new(RichText::new(view.output()).monospace().size(12.))
                .selectable(true)
                .wrap(),
        );
    }
    if view.clipped {
        ui.small("Preview truncated");
    }
}
/// Output of a script that is still running, inside its own command row.
pub(super) fn live_output(ui: &mut Ui, view: &crate::live::Preview, c: Palette) {
    ui.label(
        RichText::new("Running · Live output")
            .color(c.muted)
            .size(12.),
    );
    output(ui, view);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn file_references_are_local_distinct_and_outside_fences() {
        assert_eq!(
            references(
                "`src/lib.rs` `src/lib.rs` `../secret.rs` `https://host/a.rs` `/tmp/a.rs` `.private.rs` `x;rm.rs` `ls`\n```rs\n`example.rs`\n```\n`README.md`"
            ),
            ["src/lib.rs", "README.md"]
        );
    }
    #[test]
    fn prose_formatting_preserves_code_literals() {
        let c = colors(false);
        let code = r#"let text = "🦀 // not a comment"; // **literal**"#;
        let job = code_job(code, "rust", 13., c);
        assert_eq!(job.text, code);
        assert!(job.sections.len() > 3);
        assert_eq!(
            inline("A **word** and `**literal**`", 14., c).text,
            "A word and **literal**"
        );
        assert_eq!(
            inline("⚠\u{fe0f} **Careful ❤\u{fe0f}** `a\u{fe0f}`", 14., c).text,
            "⚠ Careful ❤ a\u{fe0f}"
        );
        assert_eq!(code_job("a\u{fe0f}", "", 13., c).text, "a\u{fe0f}");
        assert_eq!(table_start("| A | B |", "| --- | ---: |"), Some(2));
        assert_eq!(table_start("| A | B |", "| 1 | 2 |"), None);
    }
}
