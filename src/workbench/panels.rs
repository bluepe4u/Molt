use super::{
    Action, Tree,
    checkpoints::{Pending, Point},
};
use crate::ui::scroll::NamedScroll;
use crate::{
    Chat,
    art::{self, Icon},
    ui::panels::{empty_state, primary},
};
use eframe::egui::*;

pub(super) fn status_row(ui: &mut Ui, code: &str, path: &str, blocked: bool) -> Option<Action> {
    let c = art::colors(!ui.visuals().dark_mode);
    let conflict = super::changes::conflict(code);
    let untracked = code == "??";
    let staged = !code.starts_with([' ', '?']);
    let unstaged = !code.ends_with(' ');
    let (label, color) = if conflict {
        ("Conflict", ui.visuals().warn_fg_color)
    } else if untracked {
        ("New", ui.visuals().hyperlink_color)
    } else if staged && unstaged {
        ("Partial", c.accent)
    } else if staged {
        ("Staged", c.ink)
    } else if code.ends_with('D') {
        ("Deleted", c.accent)
    } else {
        ("Changed", c.muted)
    };
    let mut action = None;
    ui.horizontal(|ui| {
        let (badge, hit) = ui.allocate_exact_size(vec2(61., 22.), Sense::hover());
        ui.painter()
            .rect_filled(badge, 5., color.gamma_multiply(0.09));
        ui.painter().text(
            badge.center(),
            Align2::CENTER_CENTER,
            label,
            FontId::proportional(11.5),
            color,
        );
        hit.on_hover_text(format!("Git status: {code}"));
        let width = ui.available_width() - if staged && unstaged { 68. } else { 36. };
        ui.allocate_ui_with_layout(
            vec2(width, 24.),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.add(Label::new(RichText::new(path).monospace().size(12.)).truncate())
                    .on_hover_text(path);
            },
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            for (show, label, tip, verb) in [
                (unstaged, "+", "Stage file", "add"),
                (staged, "−", "Unstage file", "reset"),
            ] {
                if show
                    && ui
                        .add_enabled(
                            !blocked,
                            Button::new(label).small().min_size(vec2(25., 22.)),
                        )
                        .on_hover_text(tip)
                        .clicked()
                {
                    action = Some(Action::Git(vec![verb.into(), "--".into(), path.into()]));
                }
            }
        });
    });
    action
}

/// Keep the exact reviewed text selectable, with decisions outside its scroll area.
pub(super) fn review(
    ui: &mut Ui,
    root: &std::path::Path,
    action: &Action,
    blocked: bool,
) -> (bool, bool) {
    let c = art::colors(!ui.visuals().dark_mode);
    let terminal = matches!(action, Action::Terminal(..));
    let literal = format!("{}\n\n{}", root.display(), action.describe());
    let font = FontId::monospace(12.5);
    let folder_readable = !terminal || crate::agent::reviewable_folder(root);
    let readable = !terminal
        || (folder_readable
            && ui.fonts_mut(|f| {
                literal
                    .chars()
                    .all(|ch| matches!(ch, '\n' | '\t') || f.has_glyph(&font, ch))
            }));
    let enabled = !blocked && readable;
    let mut cancel = false;
    let mut apply = false;
    Frame::new()
        .corner_radius(12)
        .fill(c.raised)
        .stroke(Stroke::new(
            1_f32,
            if terminal {
                c.accent.gamma_multiply(0.55)
            } else {
                c.edge
            },
        ))
        .inner_margin(12)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::splat(18.), Sense::hover());
                art::icon(ui.painter(), r.center(), Icon::Shield, c.accent);
                ui.label(RichText::new(action.heading()).size(14.));
            });
            if action.uses_git_hooks() {
                ui.small(
                    "Uses your Git configuration and hooks. Check the folder and details below.",
                );
            }
            if !readable {
                ui.colored_label(
                    c.accent,
                    if folder_readable {
                        "Cannot display the full command or path. Run disabled."
                    } else {
                        "Cannot display the folder path exactly. Run disabled."
                    },
                );
            }
            Frame::new()
                .fill(c.bg)
                .corner_radius(8)
                .inner_margin(9)
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ScrollArea::vertical()
                        .id_salt(("review", &literal))
                        .max_height((ui.available_height() - 60.).max(48.))
                        .show_named(ui, "action review", |ui| {
                            if let Action::Terminal(cwd, script) = action {
                                crate::ui::lookalike_note(ui, &literal, c);
                                crate::ui::risk_chips(ui, &crate::agent::risks(script, cwd));
                            }
                            let text = if terminal {
                                crate::ui::literal(&literal, &font, c).into()
                            } else {
                                WidgetText::from(RichText::new(&literal).font(font))
                            };
                            ui.add(Label::new(text).selectable(true).wrap());
                        });
                });
            ui.add_space(3.);
            ui.allocate_ui_with_layout(
                vec2(ui.available_width(), 30.),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.add_space(
                        (ui.available_width() - 72. - 92. - ui.spacing().item_spacing.x).max(0.),
                    );
                    cancel = ui
                        .add(Button::new("Cancel").min_size(vec2(72., 30.)))
                        .clicked();
                    let label = if terminal { "Run once" } else { "Apply once" };
                    let button = primary(label, !ui.visuals().dark_mode);
                    apply = ui
                        .add_enabled(enabled, button.min_size(vec2(92., 30.)))
                        .clicked();
                },
            );
        });
    (cancel, apply && enabled)
}

/// Keep remediation steps visible even when the content below is scrolled.
pub(super) fn write_error(ui: &mut Ui, message: &str) -> bool {
    let color = ui.visuals().error_fg_color;
    Frame::new()
        .fill(color.gamma_multiply(0.08))
        .corner_radius(7)
        .inner_margin(9)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            let dismissed = ui
                .horizontal(|ui| {
                    ui.colored_label(color, "Workspace action failed");
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.small_button("Dismiss").clicked()
                    })
                    .inner
                })
                .inner;
            ScrollArea::vertical()
                .id_salt(("write_error", message))
                .max_height(118.)
                .show_named(ui, "workspace error", |ui| {
                    ui.add(Label::new(message).wrap().selectable(true));
                });
            dismissed
        })
        .inner
}

pub(super) fn recovery(
    ui: &mut Ui,
    points: &[Point],
    pending: Option<&Pending>,
    note: Option<&str>,
    confirm: &mut Option<Action>,
    busy: bool,
) {
    if let Some(note) = note {
        ui.add(Label::new(note).wrap().selectable(true));
        ui.separator();
    }
    if let Some(copy) = pending {
        if busy {
            ui.weak("Checkpoint in progress…");
        } else {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "Interrupted copy · inspect before discarding",
            );
            ui.weak("No verified after-image. Copy any needed text manually; restore is disabled.");
            ui.push_id("pending", |ui| {
                for (path, text) in copy.files() {
                    ui.collapsing(path.display().to_string(), |ui| {
                        if ui.small_button("Copy original text").clicked() {
                            ui.ctx().copy_text(text.into());
                        }
                        ui.add(
                            Label::new(RichText::new(text).monospace().size(12.))
                                .wrap()
                                .selectable(true),
                        );
                    });
                }
            });
            if ui.button("Discard interrupted copy…").clicked() {
                *confirm = Some(Action::Forget { interrupted: true });
            }
        }
        ui.separator();
    }
    if points.is_empty() {
        ui.weak("No completed checkpoints for this folder.");
        return;
    }
    for (idx, point) in points.iter().enumerate() {
        ui.push_id((idx, point.when), |ui| {
            ui.strong(&point.label);
            let minutes = molt::now().saturating_sub(point.when) / 60;
            let files = point.files.iter().filter(|f| f.visible());
            ui.small(format!(
                "{minutes} min ago · {} changed · {} skipped",
                files.clone().count(),
                point.skipped
            ));
            if point.joined > 0 {
                ui.small(format!(
                    "Includes {} earlier command{} of this turn",
                    point.joined,
                    if point.joined == 1 { "" } else { "s" }
                ));
            }
            // A joined point can list one file twice.
            for (n, file) in files.enumerate() {
                let title = CollapsingHeader::new(file.path.display().to_string());
                title.id_salt((n, &file.path)).show(ui, |ui| {
                    let label = if file.created() {
                        "Delete this new file…"
                    } else {
                        "Restore this file…"
                    };
                    if ui.button(label).clicked() {
                        *confirm = Some(Action::Restore(file.clone()));
                    }
                    ui.weak("− before / + after");
                    ui.add(
                        Label::new(RichText::new(file.preview()).monospace().size(12.))
                            .wrap()
                            .selectable(true),
                    );
                });
            }
            ui.separator();
        });
    }
    if ui.button("Clear folder checkpoints…").clicked() {
        *confirm = Some(Action::Forget { interrupted: false });
    }
}

pub(super) fn worktrees(
    ui: &mut Ui,
    chat: &Chat,
    head: &str,
    list: &str,
    task: &mut String,
    confirm: &mut Option<Action>,
) {
    if let Some(tree) = &chat.tree {
        ui.strong(format!("Assigned · {}", tree.branch()));
        ui.label(format!("Source: {}", tree.parent.display()));
        ui.weak(
            "Commit or copy out work first, including ignored files. Cleanup keeps your branch.",
        );
        if ui.button("Remove clean worktree…").clicked() {
            *confirm = Some(Action::Remove(tree.clone(), head.into()));
        }
    } else {
        ui.strong("Isolate a task");
        ui.weak("New chat and branch from HEAD. Uncommitted edits stay here.");
        crate::ui::named_input(
            ui.add(
                TextEdit::singleline(task)
                    .hint_text("Task name, e.g. retry-tests")
                    .char_limit(48)
                    .desired_width(f32::INFINITY),
            ),
            "Task name",
        );
        let tree = Tree {
            parent: chat.session.cwd().into(),
            origin: None,
            task: task.clone(),
        };
        let target = tree.path();
        if !tree.task.is_empty() {
            match &target {
                Ok(path) => {
                    ui.label(format!("{} · {}", tree.branch(), path.display()));
                }
                Err(e) => {
                    ui.weak(e);
                }
            }
        }
        if ui
            .add_enabled(target.is_ok(), Button::new("Create worktree…"))
            .clicked()
        {
            *confirm = Some(Action::Create(tree, head.into()));
        }
    }
    ui.separator();
    ui.strong("Repository checkouts");
    for entry in list.trim_end().split("\n\n") {
        let mut lines = entry.lines();
        let path = lines.next().unwrap_or("").trim_start_matches("worktree ");
        let head = lines.next().unwrap_or("").trim_start_matches("HEAD ");
        let branch = lines
            .next()
            .unwrap_or("Detached")
            .trim_start_matches("branch refs/heads/");
        ui.label(format!(
            "{branch} · {}",
            head.chars().take(8).collect::<String>()
        ));
        ui.add(
            Label::new(RichText::new(path).weak().size(12.))
                .wrap()
                .selectable(true),
        );
        for line in lines {
            ui.weak(line);
        }
        ui.separator();
    }
}

pub(super) fn file_size(bytes: u64) -> String {
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut n = bytes as f64;
    for unit in ["KiB", "MiB", "GiB", "TiB", "PiB", "EiB"] {
        n /= 1024.;
        if n < 1024. {
            return format!("{n:.1} {unit}");
        }
    }
    unreachable!()
}

fn preview_url(input: &str) -> Option<String> {
    if input.len() > 5 || !input.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let port = input.parse::<std::num::NonZeroU16>().ok()?;
    Some(format!("http://127.0.0.1:{port}/"))
}
/// Returns true only for an explicit switch to the local terminal.
pub(super) fn preview(ui: &mut Ui, port: &mut String) -> bool {
    let light = !ui.visuals().dark_mode;
    let c = art::colors(light);
    let available = ui.available_width();
    Frame::new()
        .stroke(Stroke::new(1_f32, c.edge))
        .corner_radius(8.)
        .inner_margin(Margin::symmetric(10, 5))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::splat(16.), Sense::hover());
                art::icon(ui.painter(), r.center(), Icon::Globe, c.muted);
                ui.label(
                    RichText::new("http://127.0.0.1:")
                        .monospace()
                        .color(c.muted),
                );
                crate::ui::named_input(
                    ui.add(
                        TextEdit::singleline(port)
                            .font(TextStyle::Monospace)
                            .frame(false)
                            .hint_text("3000")
                            .desired_width(ui.available_width())
                            .id_salt("preview-port"),
                    ),
                    "Preview port",
                );
            });
        });
    let url = preview_url(port);
    let invalid = !port.is_empty() && url.is_none();
    ui.add_space(((ui.available_height() - 184.) * 0.45).max(0.));
    empty_state(
        ui,
        Icon::Globe,
        "Preview a local site",
        "Start a server in Terminal, then enter its port above.\nOnly local addresses open in your browser.",
    );
    ui.add_space(6.);
    let mut terminal = false;
    ui.horizontal(|ui| {
        let gap = 8.;
        let width = (((available - gap) / 2.).floor()).min(124.);
        ui.spacing_mut().item_spacing.x = gap;
        ui.add_space(((available - 2. * width - gap) / 2.).max(0.));
        let size = vec2(width, 30.);
        terminal = ui
            .add(Button::new("Open terminal").min_size(size))
            .clicked();
        let open = ui
            .add_enabled(
                url.is_some(),
                primary("Open in browser", light).min_size(size),
            )
            .on_hover_text("Your browser handles cookies and redirects.");
        if open.clicked()
            && let Some(url) = url
        {
            ui.ctx().open_url(OpenUrl::new_tab(url));
        }
    });
    if invalid {
        ui.vertical_centered(|ui| {
            ui.colored_label(c.accent, "Enter a port from 1 to 65535.");
        });
    }
    terminal
}
#[cfg(test)]
#[test]
fn preview_only_opens_an_explicit_loopback_port() {
    assert_eq!(preview_url("3000").unwrap(), "http://127.0.0.1:3000/");
    for bad in [
        "",
        "0",
        "65536",
        " 80",
        "80/path",
        "localhost:80",
        "80@example.org",
        "80\n",
        "+80",
    ] {
        assert!(preview_url(bad).is_none());
    }
}
