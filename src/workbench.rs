//! Person-only file and Git workbench. Nothing here feeds the model automatically.
mod actions;
mod checkpoints;
pub(crate) use actions::{Action, Effect, Write, overlaps};
pub(crate) use checkpoints::Capture;
mod changes;
mod panels;
mod projects;
use crate::{
    art::Icon,
    files,
    process::capture,
    provider::executable,
    ui::panels::{segments, tool},
};
use eframe::egui::*;
pub(crate) use projects::Tree;
use std::{
    collections::BTreeMap,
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
    Checkpoints(PathBuf),
    Worktrees,
    History,
    Branches,
    Web,
    Terminal,
    Git,
}
enum Data {
    Files(Vec<(String, bool)>),
    Status(String, Vec<(String, String)>),
    Text(String),
    Points(Vec<checkpoints::Point>, Option<checkpoints::Pending>),
    Trees(String, String),
}
#[derive(Default)]
pub struct Workbench {
    pub open: bool,
    pub branch: String,
    branch_rx: Option<mpsc::Receiver<Option<String>>>,
    view: View,
    data: Option<Result<Data, String>>,
    rx: Option<mpsc::Receiver<Result<Data, String>>>,
    pub confirm: Option<Action>,
    pub submitted: Option<Action>,
    write_errors: BTreeMap<PathBuf, String>,
    task: String,
    message: String,
    new_branch: String,
    filter: String,
    root: PathBuf,
}
fn git(root: &Path, args: &[String]) -> Result<String, String> {
    invoke(root, args, None)
}
fn invoke(root: &Path, args: &[String], input: Option<Vec<u8>>) -> Result<String, String> {
    if root.canonicalize().as_deref().ok() != Some(root) {
        return Err("Project moved. Reopen the repository root.".into());
    }
    let mut cmd = Command::new(executable("git")?);
    for var in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_COMMON_DIR",
        "GIT_INDEX_FILE",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_PREFIX",
        "GIT_NAMESPACE",
        "GIT_CONFIG_PARAMETERS",
        "GIT_CONFIG_COUNT",
    ] {
        cmd.env_remove(var);
    }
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
        input,
        262144,
        Duration::from_secs(25),
        &AtomicBool::new(false),
    )
    .map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(format!("Git: {}{}", output.stderr, output.stdout));
    }
    if output.stdout.contains('\u{fffd}') || output.stdout.ends_with("\n[output truncated]") {
        return Err(
            "Git result exceeds 256 KiB or contains invalid text. Narrow the change set.".into(),
        );
    }
    Ok(output.stdout)
}
fn run(root: &Path, args: &[&str]) -> Result<String, String> {
    git(
        root,
        &args.iter().map(|a| a.to_string()).collect::<Vec<_>>(),
    )
}
fn repository(root: &Path) -> Result<(), String> {
    if run(root, &["rev-parse", "--is-inside-work-tree"])?.trim() != "true"
        || !run(root, &["rev-parse", "--show-prefix"])?
            .trim()
            .is_empty()
    {
        return Err("Open the Git repository root.".into());
    }
    Ok(())
}
fn query(root: &Path, view: &View) -> Result<Data, String> {
    let run = |a: &[&str]| git(root, &a.iter().map(|s| s.to_string()).collect::<Vec<_>>());
    if !matches!(
        view,
        View::Files(_) | View::Preview(_) | View::Checkpoints(_)
    ) {
        repository(root)?;
    }
    Ok(match view {
        View::Web | View::Terminal => unreachable!(),
        View::Files(path) => Data::Files(files::list(root, path)?),
        View::Preview(path) => Data::Text(files::read(root, path, 65536)?),
        View::Changes | View::Git => {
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
        View::Diff(staged) => Data::Text(changes::diff(root, *staged)?),
        View::Checkpoints(store) => Data::Points(
            checkpoints::load(root, store)?,
            checkpoints::pending(root, store)?,
        ),
        View::Worktrees => Data::Trees(
            projects::commit(root)?,
            run(&["worktree", "list", "--porcelain"])?,
        ),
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
    // On project entry, read just the small, regular HEAD file off-thread. A
    // worktree, detached HEAD or non-repository keeps the generic Git action.
    pub fn branch_hint(&mut self, ctx: &Context, root: &Path) {
        if self.root.as_os_str().is_empty() {
            self.root = root.to_owned();
            if !self.branch.is_empty() {
                return;
            }
            let (tx, rx) = mpsc::channel();
            self.branch_rx = Some(rx);
            let root = root.to_owned();
            let ctx = ctx.clone();
            thread::spawn(move || {
                let head = files::read(&root, Path::new(".git/HEAD"), 4096).ok();
                let branch = head
                    .as_deref()
                    .and_then(|s| s.trim().strip_prefix("ref: refs/heads/"))
                    .filter(|s| !s.chars().any(char::is_control))
                    .map(str::to_owned);
                let _ = tx.send(branch);
                ctx.request_repaint();
            });
        }
        if let Some(rx) = &self.branch_rx
            && let Ok(name) = rx.try_recv()
        {
            self.branch_rx = None;
            self.branch = name.unwrap_or_default();
        }
    }
    pub fn hide(&mut self) {
        self.open = false;
        self.confirm = None;
    }
    pub fn close(&mut self) {
        // A background write can finish while a different project is active.
        *self = Self {
            write_errors: std::mem::take(&mut self.write_errors),
            ..Self::default()
        };
    }
    pub fn write_failed(&mut self, root: PathBuf, message: String) {
        self.write_errors.insert(root, message);
    }
    pub fn has_write_error(&self, root: &Path) -> bool {
        self.write_errors.contains_key(root)
    }
    pub fn show_view(&mut self, ctx: &Context, root: &Path, view: View) {
        self.open = true;
        self.root = root.to_owned();
        self.view = view;
        self.load(ctx);
    }
    fn load(&mut self, ctx: &Context) {
        self.data = None;
        self.confirm = None;
        self.rx = None;
        self.filter.clear();
        if matches!(self.view, View::Web | View::Terminal) {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        let root = self.root.clone();
        let view = self.view.clone();
        let ctx = ctx.clone();
        thread::spawn(move || {
            let data = query(&root, &view);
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
            self.branch_rx = None;
            self.branch = branch.split("...").next().unwrap_or_default().into();
        }
        self.rx = None;
        self.data = Some(data);
    }
    pub fn reload_points(&mut self, ctx: &Context) {
        if self.open && matches!(self.view, View::Checkpoints(_)) {
            self.load(ctx);
        }
    }
    pub fn panel(
        &mut self,
        ui: &mut Ui,
        chat: &mut crate::Chat,
        store: Option<&Path>,
        blocked: bool,
    ) -> Option<String> {
        let mut next = None;
        let mut attach = None;
        ui.spacing_mut().item_spacing = vec2(5., 7.);
        ui.horizontal(|ui| {
            let current = match self.view {
                View::Changes | View::Diff(_) | View::Checkpoints(_) => 0,
                View::Files(_) | View::Preview(_) => 1,
                View::History | View::Branches | View::Git | View::Worktrees => 2,
                View::Web => 3,
                View::Terminal => 4,
            };
            let tabs = ui
                .scope(|ui| {
                    ui.set_max_width(ui.available_width() - 67.);
                    segments(ui, &["Changes", "Files", "Git", "Preview"], current)
                })
                .inner;
            if let Some(i) = tabs {
                next = Some(
                    [
                        View::Changes,
                        View::Files(Default::default()),
                        View::Git,
                        View::Web,
                    ][i]
                        .clone(),
                );
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if tool(ui, Icon::Close, "Close panel") {
                    self.hide();
                }
                if !matches!(self.view, View::Terminal | View::Web)
                    && tool(ui, Icon::Refresh, "Refresh")
                {
                    next = Some(self.view.clone());
                }
            });
        });
        ui.separator();
        if self.confirm.is_none()
            && let Some(error) = self.write_errors.get(&self.root)
            && panels::write_error(ui, error)
        {
            self.write_errors.remove(&self.root);
        }
        match &self.view {
            View::Changes | View::Diff(_) | View::Checkpoints(_) => {
                let views = [
                    View::Changes,
                    View::Diff(false),
                    View::Diff(true),
                    View::Checkpoints(store.unwrap_or(Path::new("")).to_owned()),
                ];
                if let Some(i) = crate::ui::panels::segment_bar(
                    ui,
                    &["Status", "Working diff", "Staged", "Recovery"],
                    views.iter().position(|v| *v == self.view).unwrap_or(0),
                    if store.is_some() { 4 } else { 3 },
                ) {
                    next = Some(views[i].clone());
                }
            }
            View::History | View::Branches | View::Git | View::Worktrees => {
                if !self.branch.is_empty() {
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(Vec2::splat(18.), Sense::hover());
                        crate::art::icon(
                            ui.painter(),
                            r.center(),
                            Icon::Branch,
                            ui.visuals().weak_text_color(),
                        );
                        ui.add(
                            Label::new(RichText::new(&self.branch).font(crate::art::bold(13.)))
                                .truncate(),
                        )
                        .on_hover_text(&self.branch);
                    });
                }
                let active = match self.view {
                    View::History => 1,
                    View::Branches => 2,
                    View::Worktrees => 3,
                    _ => 0,
                };
                if let Some(i) = crate::ui::panels::segment_bar(
                    ui,
                    &["Changes", "History", "Branches", "Worktrees", "Remotes"],
                    active,
                    4,
                ) {
                    next = Some(
                        [View::Git, View::History, View::Branches, View::Worktrees][i].clone(),
                    );
                }
            }
            View::Web | View::Terminal => {
                let web = self.view == View::Web;
                if web {
                    ui.add_enabled(
                        false,
                        TextEdit::singleline(&mut "localhost:3000").desired_width(f32::INFINITY),
                    );
                }
                ui.add_space(ui.available_height() * 0.36);
                ui.vertical_centered(|ui| {
                    ui.heading(if web {
                        "Preview a local site"
                    } else {
                        "Terminal"
                    });
                    ui.weak(if web {
                        "Interface preview only. No browser or local service is started."
                    } else {
                        "Interface preview only. No terminal is running."
                    });
                    ui.add_enabled(
                        false,
                        Button::new(if web { "Open" } else { "Open a terminal" }),
                    );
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
                            self.root
                                .file_name()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .into_owned()
                        } else {
                            p.display().to_string()
                        })
                        .truncate(),
                    );
                });
            }
        }
        if matches!(self.view, View::Files(_)) {
            ui.add(
                TextEdit::singleline(&mut self.filter)
                    .hint_text("Filter this folder")
                    .margin(vec2(10., 8.))
                    .desired_width(f32::INFINITY),
            );
        }
        if blocked {
            ui.weak("Writes paused · finish active jobs and reviews first.");
        }
        if let Some(action) = &self.confirm {
            ui.strong(action.heading());
            if action.uses_git_hooks() {
                ui.small(
                    "Uses your Git configuration and hooks. Check the folder and details below.",
                );
            }
            let mut cancel = false;
            let mut apply = false;
            ui.horizontal(|ui| {
                cancel = ui.button("Cancel").clicked();
                apply = ui
                    .add_enabled(!blocked, Button::new("Apply once"))
                    .clicked();
            });
            ScrollArea::vertical().show(ui, |ui| {
                ui.add(
                    Label::new(
                        RichText::new(format!("{}\n\n{}", self.root.display(), action.describe()))
                            .monospace(),
                    )
                    .selectable(true)
                    .wrap(),
                );
            });
            if cancel {
                self.confirm = None;
            } else if apply && !blocked {
                self.write_errors.remove(&self.root);
                self.submitted = self.confirm.take();
            }
            return None;
        }
        if matches!(self.view, View::Checkpoints(_)) {
            ui.checkbox(
                &mut chat.checkpoint,
                "Checkpoint before each approved shell",
            );
            ui.weak("This chat until restart. Shared local plaintext. Tracked text only · 128 KiB/file · 4 MiB total. Hidden, sensitive-name and build files skipped. Not a full backup.");
            ui.separator();
        }
        if let Some(Ok(Data::Status(branch, changes))) = &self.data {
            let count = changes.len();
            let conflicts = changes
                .iter()
                .filter(|(xy, _)| changes::conflict(xy))
                .count();
            if conflicts > 0 {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    format!("{conflicts} unresolved · resolve conflicts before committing"),
                );
            }
            let status = format!("{count} change{}", if count == 1 { "" } else { "s" });
            let title = if self.view == View::Git {
                status
            } else {
                format!("{branch}  ·  {status}")
            };
            ui.add(
                Label::new(RichText::new(title).color(ui.visuals().weak_text_color())).truncate(),
            )
            .on_hover_text(branch);
            ui.horizontal(|ui| {
                ui.add(
                    TextEdit::singleline(&mut self.message)
                        .hint_text("Commit message")
                        .margin(vec2(9., 7.))
                        .desired_width((ui.available_width() - 101.).max(60.)),
                );
                if ui
                    .add_enabled(
                        conflicts == 0
                            && !self.message.trim().is_empty()
                            && changes.iter().any(|(s, _)| !s.starts_with([' ', '?'])),
                        Button::new("Commit"),
                    )
                    .on_hover_text("Commit staged files")
                    .clicked()
                {
                    self.confirm = Some(Action::Git(vec![
                        "commit".into(),
                        "-m".into(),
                        self.message.clone(),
                    ]));
                }
            });
            ui.separator();
        }
        if self.view == View::Branches && matches!(self.data, Some(Ok(_))) {
            ui.horizontal(|ui| {
                ui.add(
                    TextEdit::singleline(&mut self.new_branch)
                        .hint_text("New branch")
                        .margin(vec2(9., 7.))
                        .desired_width((ui.available_width() - 101.).max(60.)),
                );
                if ui
                    .add_enabled(
                        !self.new_branch.is_empty() && !self.new_branch.starts_with('-'),
                        Button::new("Create"),
                    )
                    .clicked()
                {
                    self.confirm = Some(Action::Git(vec![
                        "switch".into(),
                        "-c".into(),
                        self.new_branch.clone(),
                    ]));
                }
            });
        }
        if !matches!(self.view, View::Web | View::Terminal) {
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
                        Some(Ok(Data::Points(points, pending))) => {
                            panels::recovery(
                                ui,
                                points,
                                pending.as_ref(),
                                &mut self.confirm,
                                blocked,
                            );
                        }
                        Some(Ok(Data::Trees(head, list))) => {
                            panels::worktrees(
                                ui,
                                chat,
                                head,
                                list,
                                &mut self.task,
                                &mut self.confirm,
                            );
                        }
                        Some(Ok(Data::Files(files))) => {
                            if files.is_empty() {
                                ui.weak("Empty folder");
                            }
                            if let View::Files(base) = &self.view {
                                let query = self.filter.to_lowercase();
                                let mut matched = false;
                                for (name, dir) in files {
                                    if !name.to_lowercase().contains(&query) {
                                        continue;
                                    }
                                    matched = true;
                                    let (r, hit) = ui.allocate_exact_size(
                                        vec2(ui.available_width(), 23.),
                                        Sense::click(),
                                    );
                                    let c = crate::art::colors(!ui.visuals().dark_mode);
                                    let p = ui.painter();
                                    if hit.hovered() {
                                        p.rect_filled(r, 6., c.hover);
                                    }
                                    let at = r.left_center() + vec2(11., 0.);
                                    if *dir {
                                        crate::art::icon(
                                            p,
                                            at,
                                            crate::art::Icon::Folder,
                                            Color32::from_rgb(151, 126, 229),
                                        );
                                    } else {
                                        p.rect_stroke(
                                            Rect::from_center_size(at, vec2(10., 13.)),
                                            2.,
                                            Stroke::new(1_f32, c.muted),
                                            StrokeKind::Inside,
                                        );
                                    }
                                    crate::ui::line(
                                        p,
                                        r.left_center() + vec2(26., 0.),
                                        r.width() - 33.,
                                        name,
                                        FontId::proportional(13.),
                                        c.ink,
                                    );
                                    if hit
                                        .on_hover_cursor(CursorIcon::PointingHand)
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
                                if !matched && !files.is_empty() {
                                    ui.weak("No matching files or folders");
                                }
                            }
                        }
                        Some(Ok(Data::Status(_, changes))) => {
                            if changes.is_empty() {
                                ui.add_space(48.);
                                ui.vertical_centered(|ui| {
                                    ui.strong("Nothing to commit");
                                    ui.weak("Working tree clean");
                                });
                            }
                            for (code, path) in changes {
                                ui.horizontal(|ui| {
                                    if changes::conflict(code) {
                                        ui.colored_label(ui.visuals().warn_fg_color, code)
                                            .on_hover_text(
                                                "Unresolved conflict · resolve before staging",
                                            );
                                    } else {
                                        ui.monospace(code);
                                    }
                                    ui.allocate_ui_with_layout(
                                        vec2(ui.available_width() - 70., 24.),
                                        Layout::left_to_right(Align::Center),
                                        |ui| {
                                            ui.add(Label::new(path).truncate()).on_hover_text(path);
                                        },
                                    );
                                    if !code.ends_with(' ')
                                        && ui
                                            .small_button("+")
                                            .on_hover_text("Stage file")
                                            .clicked()
                                    {
                                        self.confirm = Some(Action::Git(vec![
                                            "add".into(),
                                            "--".into(),
                                            path.clone(),
                                        ]));
                                    }
                                    if !code.starts_with([' ', '?'])
                                        && ui
                                            .small_button("−")
                                            .on_hover_text("Unstage file")
                                            .clicked()
                                    {
                                        self.confirm = Some(Action::Git(vec![
                                            "reset".into(),
                                            "--".into(),
                                            path.clone(),
                                        ]));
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
                                        self.confirm = Some(Action::Git(vec![
                                            "switch".into(),
                                            "--".into(),
                                            branch.into(),
                                        ]))
                                    }
                                }
                            } else if matches!(self.view, View::Diff(_)) {
                                ui.spacing_mut().item_spacing.y = 0.;
                                let hunks = changes::hunks(text);
                                let staged = self.view == View::Diff(true);
                                for (at, line) in text.lines().enumerate() {
                                    if hunks.binary_search(&at).is_ok()
                                        && ui
                                            .small_button(if staged {
                                                "Unstage hunk…"
                                            } else {
                                                "Stage hunk…"
                                            })
                                            .clicked()
                                    {
                                        self.confirm = changes::Hunk::select(text, at, staged)
                                            .map(Action::Hunk);
                                    }
                                    let dark = ui.visuals().dark_mode;
                                    let color = if line.starts_with('+') {
                                        if dark {
                                            Color32::from_rgb(103, 209, 152)
                                        } else {
                                            Color32::from_rgb(13, 101, 61)
                                        }
                                    } else if line.starts_with('-') {
                                        if dark {
                                            Color32::from_rgb(250, 131, 128)
                                        } else {
                                            Color32::from_rgb(166, 40, 44)
                                        }
                                    } else {
                                        ui.visuals().text_color()
                                    };
                                    let fill = if line.starts_with(['+', '-']) {
                                        color.gamma_multiply(0.15)
                                    } else {
                                        Color32::TRANSPARENT
                                    };
                                    Frame::new()
                                        .fill(fill)
                                        .inner_margin(Margin::symmetric(7, 1))
                                        .show(ui, |ui| {
                                            ui.set_min_width(ui.available_width());
                                            ui.add(
                                                Label::new(
                                                    RichText::new(line)
                                                        .monospace()
                                                        .size(12.)
                                                        .color(color),
                                                )
                                                .selectable(true)
                                                .wrap(),
                                            );
                                        });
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
        }
        if let Some(view) = next {
            self.view = view;
            self.load(ui.ctx());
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
        git(
            &root,
            &[
                "symbolic-ref".into(),
                "HEAD".into(),
                "refs/heads/ui/picker".into(),
            ],
        )
        .unwrap();
        let mut bench = Workbench::default();
        bench.branch_hint(&Context::default(), &root);
        assert_eq!(
            bench
                .branch_rx
                .take()
                .unwrap()
                .recv_timeout(Duration::from_secs(5))
                .unwrap()
                .as_deref(),
            Some("ui/picker")
        );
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

#[cfg(test)]
mod acceptance;
