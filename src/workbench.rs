//! Person-only file and Git workbench. Nothing here feeds the model automatically.
use crate::{files, process::capture, provider::executable};
use eframe::egui::*;
use std::{
    path::{Path, PathBuf},
    process::Command,
    sync::{atomic::AtomicBool, mpsc},
    thread,
    time::Duration,
};

#[derive(PartialEq, Clone, Debug, Default)]
pub enum View {
    Files(PathBuf),
    Preview(PathBuf),
    #[default]
    Changes,
    Diff(bool),
    History,
    Branches,
}
#[derive(Debug)]
enum Data {
    Files(Vec<(String, bool)>),
    Status(String, Vec<(String, String)>),
    Text(String),
}
#[derive(Default)]
pub struct Workbench {
    pub open: bool,
    pub branch: String,
    view: View,
    data: Option<Result<Data, String>>,
    rx: Option<mpsc::Receiver<Result<Data, String>>>,
    pub confirm: Option<Vec<String>>,
    message: String,
    new_branch: String,
    root: PathBuf,
}
fn git(root: &Path, args: &[String]) -> Result<String, String> {
    let mut cmd = Command::new(executable("git")?);
    cmd.current_dir(root)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .args([
            "--no-pager",
            "--literal-pathspecs",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "color.ui=false",
        ])
        .args(args);
    let output = capture(
        cmd,
        None,
        262144,
        Duration::from_secs(25),
        &AtomicBool::new(false),
    )
    .map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(format!("Git: {}{}", output.stderr, output.stdout));
    }
    Ok(output.stdout)
}
fn query(root: &Path, view: &View) -> Result<Data, String> {
    let run = |a: &[&str]| git(root, &a.iter().map(|s| s.to_string()).collect::<Vec<_>>());
    if !matches!(view, View::Files(_) | View::Preview(_))
        && !run(&["rev-parse", "--show-prefix"])?.trim().is_empty()
    {
        return Err("Open the Git repository root to use the Git workbench.".into());
    }
    Ok(match view {
        View::Files(path) => Data::Files(files::list(root, path)?),
        View::Preview(path) => Data::Text(files::read(root, path, 65536)?),
        View::Changes => {
            let raw = run(&[
                "status",
                "--porcelain=v1",
                "--branch",
                "--no-renames",
                "-z",
                "--untracked-files=all",
            ])?;
            if !raw.ends_with('\0') || raw.contains('\u{fffd}') {
                return Err("Git status too large or contains invalid filenames.".into());
            }
            let mut lines = raw.split_terminator('\0');
            let branch = lines
                .next()
                .unwrap_or_default()
                .trim_start_matches("## ")
                .trim_start_matches("No commits yet on ")
                .to_owned();
            let mut changes = Vec::new();
            for line in lines {
                if line.as_bytes().get(2) != Some(&b' ') || !line.is_char_boundary(2) {
                    return Err("Invalid Git status".into());
                }
                changes.push((line[..2].into(), line[3..].into()));
            }
            Data::Status(branch, changes)
        }
        View::Diff(staged) => {
            let mut args = vec!["diff", "--no-ext-diff", "--no-textconv", "--no-color"];
            if *staged {
                args.push("--cached")
            };
            args.push("--");
            Data::Text(run(&args)?)
        }
        View::History => Data::Text(run(&[
            "log",
            "-30",
            "--date=short",
            "--format=%h  %ad  %s",
        ])?),
        View::Branches => Data::Text(run(&["branch", "--format=%(HEAD) %(refname:short)"])?),
    })
}
impl Workbench {
    pub fn close(&mut self) {
        *self = Self::default();
    }
    pub fn show_view(&mut self, ctx: &Context, root: &Path, view: View) {
        self.open = true;
        self.root = root.to_owned();
        self.view = view;
        self.load(ctx, None);
    }
    fn load(&mut self, ctx: &Context, action: Option<Vec<String>>) {
        self.data = None;
        self.confirm = None;
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        let root = self.root.clone();
        let view = self.view.clone();
        let ctx = ctx.clone();
        thread::spawn(move || {
            let data = action
                .map_or(Ok(()), |args| git(&root, &args).map(|_| ()))
                .and_then(|_| query(&root, &view));
            let _ = tx.send(data);
            ctx.request_repaint();
        });
    }
    pub fn poll(&mut self, ctx: &Context) {
        let Some(rx) = &self.rx else { return };
        let data = match rx.try_recv() {
            Ok(d) => d,
            Err(mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_secs(1));
                return;
            }
            Err(_) => Err("Workspace operation interrupted".into()),
        };
        if let Ok(Data::Status(branch, _)) = &data {
            self.branch = branch.split("...").next().unwrap_or_default().into();
        }
        self.rx = None;
        self.data = Some(data);
    }
    pub fn panel(&mut self, ui: &mut Ui) -> Option<String> {
        let mut next = None;
        let mut attach = None;
        ui.spacing_mut().item_spacing = vec2(5., 7.);
        ui.horizontal(|ui| {
            for (name, view, selected) in [
                (
                    "Changes",
                    View::Changes,
                    matches!(self.view, View::Changes | View::Diff(_)),
                ),
                (
                    "Files",
                    View::Files(PathBuf::new()),
                    matches!(self.view, View::Files(_) | View::Preview(_)),
                ),
                (
                    "Git",
                    View::History,
                    matches!(self.view, View::Branches | View::History),
                ),
            ] {
                if ui.selectable_label(selected, name).clicked() {
                    next = Some(view)
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.small_button("×").on_hover_text("Close").clicked() {
                    self.open = false;
                    self.confirm = None;
                }
                if ui.small_button("↻").on_hover_text("Refresh").clicked() {
                    next = Some(self.view.clone());
                }
            });
        });
        ui.separator();
        match &self.view {
            View::Changes | View::Diff(_) => {
                ui.horizontal(|ui| {
                    for (name, v) in [
                        ("Status", View::Changes),
                        ("Working diff", View::Diff(false)),
                        ("Staged", View::Diff(true)),
                    ] {
                        if ui.selectable_label(self.view == v, name).clicked() {
                            next = Some(v)
                        }
                    }
                });
            }
            View::History | View::Branches => {
                ui.horizontal(|ui| {
                    if ui
                        .selectable_label(self.view == View::History, "History")
                        .clicked()
                    {
                        next = Some(View::History)
                    }
                    if ui
                        .selectable_label(self.view == View::Branches, "Branches")
                        .clicked()
                    {
                        next = Some(View::Branches)
                    }
                });
            }
            View::Files(p) | View::Preview(p) => {
                ui.horizontal(|ui| {
                    if let Some(parent) = p.parent()
                        && ui.small_button("←").clicked()
                    {
                        next = Some(View::Files(parent.to_owned()))
                    }
                    ui.add(
                        Label::new(if p.as_os_str().is_empty() {
                            "Project files".to_string()
                        } else {
                            p.display().to_string()
                        })
                        .truncate(),
                    );
                });
            }
        }
        if let Some(args) = &self.confirm {
            ui.label("Confirm Git action");
            ui.small("Uses your Git configuration and hooks. Check the folder and each argument.");
            let mut cancel = false;
            let mut apply = false;
            ui.horizontal(|ui| {
                cancel = ui.button("Cancel").clicked();
                apply = ui.button("Apply once").clicked();
            });
            ScrollArea::vertical().show(ui, |ui| {
                ui.monospace(format!(
                    "{}\ngit {}",
                    self.root.display(),
                    serde_json::to_string_pretty(args).unwrap()
                ));
            });
            if cancel {
                self.confirm = None;
            } else if apply {
                let action = self.confirm.take();
                self.view = View::Changes;
                self.load(ui.ctx(), action);
            }
            return None;
        }
        if let Some(Ok(Data::Status(branch, changes))) = &self.data {
            ui.add(
                Label::new(
                    RichText::new(format!("{branch}  ·  {} changes", changes.len())).strong(),
                )
                .truncate(),
            )
            .on_hover_text(branch);
            ui.horizontal(|ui| {
                ui.add(
                    TextEdit::singleline(&mut self.message)
                        .hint_text("Commit message")
                        .desired_width((ui.available_width() - 80.).max(60.)),
                );
                if ui
                    .add_enabled(
                        !self.message.trim().is_empty()
                            && changes.iter().any(|(s, _)| !s.starts_with([' ', '?'])),
                        Button::new("Commit"),
                    )
                    .on_hover_text("Commit staged files")
                    .clicked()
                {
                    self.confirm = Some(vec!["commit".into(), "-m".into(), self.message.clone()]);
                }
            });
            ui.separator();
        }
        if self.view == View::Branches && matches!(self.data, Some(Ok(_))) {
            ui.horizontal(|ui| {
                ui.add(
                    TextEdit::singleline(&mut self.new_branch)
                        .hint_text("New branch")
                        .desired_width((ui.available_width() - 80.).max(60.)),
                );
                if ui
                    .add_enabled(
                        !self.new_branch.is_empty() && !self.new_branch.starts_with('-'),
                        Button::new("Create"),
                    )
                    .clicked()
                {
                    self.confirm =
                        Some(vec!["switch".into(), "-c".into(), self.new_branch.clone()]);
                }
            });
        }
        ScrollArea::vertical()
            .id_salt(("work", format!("{:?}", self.view)))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_max_width(ui.available_width() - 5.);
                match &self.data {
                    None => {
                        ui.weak("Loading…");
                    }
                    Some(Err(e)) => {
                        ui.label(e);
                    }
                    Some(Ok(Data::Files(files))) => {
                        if files.is_empty() {
                            ui.weak("Empty folder");
                        }
                        if let View::Files(base) = &self.view {
                            for (name, dir) in files {
                                let label = if *dir {
                                    format!("▸  {name}")
                                } else {
                                    format!("    {name}")
                                };
                                if ui
                                    .add(Button::new(label).frame(false).truncate())
                                    .on_hover_text(name)
                                    .clicked()
                                {
                                    next = Some(if *dir {
                                        View::Files(base.join(name))
                                    } else {
                                        View::Preview(base.join(name))
                                    })
                                }
                            }
                        }
                    }
                    Some(Ok(Data::Status(_, changes))) => {
                        if changes.is_empty() {
                            ui.weak("Working tree clean");
                        }
                        for (code, path) in changes {
                            ui.horizontal(|ui| {
                                ui.monospace(code);
                                ui.add_sized(
                                    [ui.available_width() - 62., 20.],
                                    Label::new(path).truncate(),
                                )
                                .on_hover_text(path);
                                if !code.ends_with(' ')
                                    && ui.small_button("+").on_hover_text("Stage file").clicked()
                                {
                                    self.confirm =
                                        Some(vec!["add".into(), "--".into(), path.clone()]);
                                }
                                if !code.starts_with([' ', '?'])
                                    && ui.small_button("−").on_hover_text("Unstage file").clicked()
                                {
                                    self.confirm =
                                        Some(vec!["reset".into(), "--".into(), path.clone()]);
                                }
                            });
                        }
                    }
                    Some(Ok(Data::Text(text))) => {
                        if text.is_empty() {
                            ui.weak("Nothing to display");
                        }
                        if let View::Preview(path) = &self.view
                            && ui.button("Add text to draft").clicked()
                        {
                            attach =
                                Some(format!("\nFile: {}\n```\n{text}\n```\n", path.display()));
                        }
                        if self.view == View::Branches {
                            for line in text.lines() {
                                let branch = line.trim();
                                if ui
                                    .add_enabled(
                                        !branch.starts_with('*'),
                                        Button::new(branch).frame(false),
                                    )
                                    .clicked()
                                {
                                    self.confirm =
                                        Some(vec!["switch".into(), "--".into(), branch.into()])
                                }
                            }
                        } else if matches!(self.view, View::Diff(_)) {
                            ui.spacing_mut().item_spacing.y = 0.;
                            for line in text.lines() {
                                let color = if line.starts_with('+') {
                                    Color32::from_rgb(69, 173, 122)
                                } else if line.starts_with('-') {
                                    Color32::from_rgb(226, 103, 101)
                                } else {
                                    ui.visuals().text_color()
                                };
                                ui.add(
                                    Label::new(
                                        RichText::new(line).monospace().size(12.).color(color),
                                    )
                                    .selectable(true)
                                    .wrap(),
                                );
                            }
                        } else {
                            ui.add(
                                Label::new(RichText::new(text).monospace().size(12.))
                                    .selectable(true)
                                    .wrap(),
                            );
                        }
                    }
                }
            });
        if let Some(view) = next {
            self.view = view;
            self.load(ui.ctx(), None);
        }
        attach
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn temporary_repo_status_stage_and_diff() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        git(&root, &["init".into()]).unwrap();
        let nested = root.join("nested");
        std::fs::create_dir(&nested).unwrap();
        assert!(query(&nested, &View::Branches).is_err());
        let name = "a [1].txt";
        std::fs::write(root.join(name), "test\n").unwrap();
        let Data::Status(_, changes) = query(&root, &View::Changes).unwrap() else {
            panic!()
        };
        assert_eq!(changes, vec![("??".into(), name.into())]);
        git(&root, &["add".into(), "--".into(), name.into()]).unwrap();
        let Data::Text(diff) = query(&root, &View::Diff(true)).unwrap() else {
            panic!()
        };
        assert!(diff.contains("+test"));
        git(&root, &["reset".into(), "--".into(), name.into()]).unwrap();
        let Data::Text(diff) = query(&root, &View::Diff(true)).unwrap() else {
            panic!()
        };
        assert!(diff.is_empty());
    }
}
