use super::{
    Action, Tree,
    checkpoints::{Pending, Point},
};
use crate::Chat;
use eframe::egui::*;

pub(super) fn recovery(
    ui: &mut Ui,
    points: &[Point],
    pending: Option<&Pending>,
    confirm: &mut Option<Action>,
    busy: bool,
) {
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
            ui.small(format!(
                "{minutes} min ago · {} changed · {} skipped",
                point.files.len(),
                point.skipped
            ));
            for file in &point.files {
                ui.collapsing(file.path.display().to_string(), |ui| {
                    if ui.button("Restore this file…").clicked() {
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
        ui.add(
            TextEdit::singleline(task)
                .hint_text("Task name, e.g. retry-tests")
                .char_limit(48)
                .desired_width(f32::INFINITY),
        );
        let tree = Tree {
            parent: chat.session.cwd().into(),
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
