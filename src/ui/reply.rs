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
                        Label::new(code_job(&code, language, size - 1., c))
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
        let label = match (interrupted, shell) {
            (true, _) => "Interrupted · Preview only · Not sent back",
            (_, true) => "Running · Live output",
            _ => "Receiving · Preview only",
        };
        ui.label(
            RichText::new(label)
                .color(if interrupted { c.accent } else { c.muted })
                .size(12.),
        );
        if !view.summary.is_empty() {
            ui.collapsing("Provider summary", |ui| {
                ui.add(Label::new(&view.summary).selectable(true).wrap());
            });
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
        for (name, output) in [("stdout", &view.stdout), ("stderr", &view.stderr)] {
            if !output.is_empty() {
                ui.small(name);
                ui.add(
                    Label::new(RichText::new(output).monospace().size(12.))
                        .selectable(true)
                        .wrap(),
                );
            }
        }
        if view.clipped {
            ui.small("Preview truncated");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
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
        assert_eq!(table_start("| A | B |", "| --- | ---: |"), Some(2));
        assert_eq!(table_start("| A | B |", "| 1 | 2 |"), None);
    }
}
