//! Person-only file and Git workbench. Nothing here feeds the model automatically.
mod actions;
mod checkpoints;
pub(crate) use actions::{Action, Effect, Write, overlaps};
pub(crate) use checkpoints::{Capture, Turn, TurnId, Turns, Undo};
mod changes;
mod diff_ui;
mod panels;
mod private;
mod projects;
use crate::ui::scroll::NamedScroll;
use crate::{
    art::{self, Icon},
    files,
    process::capture,
    provider::executable,
    ui::panels::{empty_state, segments, tool},
};
use eframe::egui::*;
pub(crate) use private::Mark;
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
struct FileRow {
    name: String,
    directory: bool,
    bytes: Option<u64>,
    state: private::State,
}

enum Data {
    /// With the reason when the project's private list cannot be used.
    Files(Vec<FileRow>, Option<String>),
    Preview(String, private::State),
    Status(String, Vec<(String, String)>),
    Text(String),
    Points {
        points: Vec<checkpoints::Point>,
        pending: Option<checkpoints::Pending>,
        undo: Option<Result<Undo, String>>,
    },
    Trees(String, String),
}
#[derive(Default)]
pub struct Workbench {
    pub open: bool,
    pub terminals: crate::terminal::Terminals,
    preview_port: String,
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
    /// The turn to review once Recovery has loaded.
    undo: Option<(uuid::Uuid, usize)>,
}
// Mirror Git's branch syntax locally. Only the reviewed Git operation can
// decide repository-specific questions such as an existing ref or lock.
fn branch_error(name: &str) -> Option<&'static str> {
    if name.is_empty() {
        Some("Enter a branch name.")
    } else if name.contains(char::is_whitespace) {
        Some("Replace spaces with hyphens, for example my-branch.")
    } else if name.starts_with('-') || name == "HEAD" {
        Some("Choose a name other than HEAD that doesn’t start with a hyphen.")
    } else if name.contains(char::is_control)
        || name.contains(['~', '^', ':', '?', '*', '[', '\\'])
        || name.contains("..")
        || name.contains("@{")
        || name.ends_with('.')
        || name
            .split('/')
            .any(|part| part.is_empty() || part.starts_with('.') || part.ends_with(".lock"))
    {
        Some("Invalid branch name. Try letters, numbers, hyphens and slashes, like feature/login.")
    } else {
        None
    }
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
        .env("GIT_NO_LAZY_FETCH", "1")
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
/// Recovery, with a turn's undo to review when the person asked for one.
fn recovery(root: &Path, store: &Path, undo: Option<(uuid::Uuid, usize)>) -> Result<Data, String> {
    Ok(Data::Points {
        points: checkpoints::load(root, store)?,
        pending: checkpoints::pending(root, store)?,
        undo: undo.map(|turn| checkpoints::plan(root, store, turn)),
    })
}
fn query(root: &Path, view: &View) -> Result<Data, String> {
    let run = |a: &[&str]| git(root, &a.iter().map(|s| s.to_string()).collect::<Vec<_>>());
    if !matches!(
        view,
        View::Files(_) | View::Preview(_) | View::Checkpoints(_)
    ) {
        repository(root)?;
    }
    if matches!(view, View::Files(_) | View::Preview(_)) {
        // Ask here, off the window's thread. The marks and their review say the answer.
        crate::process::confine::available();
    }
    Ok(match view {
        View::Web | View::Terminal => unreachable!(),
        View::Files(path) => {
            // The native reader already checked the directory. Keep per-entry
            // metadata on this worker and never follow a replaced file link.
            let base = root.join(path);
            let (marks, broken) = match files::Private::load(root) {
                Ok(list) => (list, None),
                Err(e) => (Default::default(), Some(e)),
            };
            let entries = files::list(root, path)?
                .into_iter()
                .map(|(name, directory)| {
                    let bytes = if directory {
                        None
                    } else {
                        base.join(&name)
                            .symlink_metadata()
                            .ok()
                            .filter(|m| m.is_file())
                            .map(|m| m.len())
                    };
                    FileRow {
                        state: private::State::of(&marks, &path.join(&name)),
                        name,
                        directory,
                        bytes,
                    }
                })
                .collect();
            Data::Files(entries, broken)
        }
        View::Preview(path) => Data::Preview(
            files::read(root, path, 65536)?,
            private::State::of(&files::Private::load(root).unwrap_or_default(), path),
        ),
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
        View::Checkpoints(store) => recovery(root, store, None)?,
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
        if !root.as_os_str().is_empty() && self.root.as_os_str().is_empty() {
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
    pub fn terminal_open(&self) -> bool {
        self.open && self.view == View::Terminal
    }
    pub fn hide(&mut self) {
        self.open = false;
        self.confirm = None;
    }
    pub fn close(&mut self) {
        // A background write can finish while a different project is active.
        *self = Self {
            terminals: std::mem::take(&mut self.terminals),
            write_errors: std::mem::take(&mut self.write_errors),
            ..Self::default()
        };
    }
    pub fn write_failed(&mut self, root: PathBuf, message: String) {
        self.write_errors.insert(root, message);
    }
    #[cfg(test)]
    pub fn loading(&self) -> bool {
        self.rx.is_some()
    }
    pub fn has_write_error(&self, root: &Path) -> bool {
        self.write_errors.contains_key(root)
    }
    pub fn show_view(&mut self, ctx: &Context, root: &Path, view: View) {
        if root.as_os_str().is_empty() {
            return;
        }
        self.open = true;
        self.root = root.to_owned();
        self.view = view;
        self.load(ctx);
    }
    /// Opens Recovery and, once the files are compared, the review.
    pub fn review_undo(
        &mut self,
        ctx: &Context,
        root: &Path,
        store: &Path,
        turn: (uuid::Uuid, usize),
    ) {
        self.undo = Some(turn);
        self.show_view(ctx, root, View::Checkpoints(store.to_owned()));
    }
    fn load(&mut self, ctx: &Context) {
        let undo = self.undo.take();
        self.data = None;
        self.confirm = None;
        self.rx = None;
        self.filter.clear();
        if self.view == View::Terminal {
            self.terminals.focus(ctx, &self.root);
            return;
        }
        if self.view == View::Web {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        let root = self.root.clone();
        let view = self.view.clone();
        let ctx = ctx.clone();
        thread::spawn(move || {
            let data = match &view {
                View::Checkpoints(store) => recovery(&root, store, undo),
                _ => query(&root, &view),
            };
            let _ = tx.send(data);
            ctx.request_repaint();
        });
    }
    pub fn poll(&mut self, ctx: &Context) -> bool {
        let Some(rx) = &self.rx else { return false };
        let mut data = match rx.try_recv() {
            Ok(d) => d,
            Err(mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_secs(1));
                return false;
            }
            Err(_) => Err("Workspace operation interrupted".into()),
        };
        if let Ok(Data::Status(branch, _)) = &data {
            self.branch_rx = None;
            self.branch = branch.split("...").next().unwrap_or_default().into();
        } else if self.view == View::Branches
            && let Ok(Data::Text(branches)) = &data
        {
            self.branch_rx = None;
            self.branch = branches
                .lines()
                .find_map(|line| line.strip_prefix("* "))
                .unwrap_or_default()
                .into();
            if self.new_branch == self.branch {
                self.new_branch.clear();
            }
        }
        if let Ok(Data::Points { undo, .. }) = &mut data
            && let Some(Ok(plan)) = undo.take_if(|plan| plan.is_ok())
        {
            self.confirm = Some(Action::Undo(plan));
        }
        self.rx = None;
        self.data = Some(data);
        matches!(
            self.view,
            View::Changes | View::Git | View::History | View::Branches | View::Worktrees
        )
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
        let c = art::colors(!ui.visuals().dark_mode);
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
                    // Keep all tabs stationary when Refresh disappears in Preview or Terminal.
                    ui.set_max_width(ui.available_width() - 67.);
                    segments(
                        ui,
                        &["Changes", "Files", "Git", "Preview", "Terminal"],
                        current,
                    )
                })
                .inner;
            if let Some(i) = tabs {
                next = Some(
                    [
                        View::Changes,
                        View::Files(Default::default()),
                        View::Git,
                        View::Web,
                        View::Terminal,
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
        if !self.open {
            return None;
        }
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
                    store
                        .is_none()
                        .then_some((3, "Recovery requires local storage.")),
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
                        ui.label(crate::ui::name_galley(
                            ui.painter(),
                            &self.branch,
                            ui.available_width(),
                            FontId::proportional(13.),
                            c.ink,
                        ))
                        .on_hover_text(&self.branch);
                    });
                }
                let active = match self.view {
                    View::History => 1,
                    View::Branches => 2,
                    View::Worktrees => 3,
                    _ => 0,
                };
                if let Some(i) = crate::ui::panels::segments(
                    ui,
                    &["Changes", "History", "Branches", "Worktrees"],
                    active,
                ) {
                    next = Some(
                        [View::Git, View::History, View::Branches, View::Worktrees][i].clone(),
                    );
                }
            }
            View::Web => {
                if panels::preview(ui, &mut self.preview_port) {
                    next = Some(View::Terminal);
                }
            }
            View::Terminal => {
                if self.confirm.is_none() {
                    self.confirm = self.terminals.panel(ui, &self.root, blocked);
                    if let Some(view) = next {
                        self.view = view;
                        self.load(ui.ctx());
                    }
                    return None;
                }
            }
            View::Files(p) | View::Preview(p) => {
                ui.horizontal(|ui| {
                    if let Some(parent) = p.parent()
                        && ui
                            .small_button("←")
                            .on_hover_text("Parent folder")
                            .clicked()
                    {
                        next = Some(View::Files(parent.to_owned()))
                    }
                    let name = if p.as_os_str().is_empty() {
                        self.root
                            .file_name()
                            .unwrap_or(self.root.as_os_str())
                            .to_string_lossy()
                    } else {
                        p.to_string_lossy()
                    };
                    ui.label(crate::ui::name_galley(
                        ui.painter(),
                        &name,
                        ui.available_width(),
                        FontId::proportional(13.),
                        c.ink,
                    ))
                    .on_hover_text(self.root.join(p).display().to_string());
                });
            }
        }
        if matches!(self.view, View::Files(_)) {
            crate::ui::named_input(
                ui.add(
                    TextEdit::singleline(&mut self.filter)
                        .hint_text("Filter this folder")
                        .margin(vec2(10., 8.))
                        .desired_width(f32::INFINITY),
                ),
                "Filter this folder",
            );
        }
        if blocked && self.view != View::Web {
            ui.weak("Writes paused · finish active jobs and reviews first.");
        }
        if let Some(action) = &self.confirm {
            let (cancel, apply) = panels::review(ui, &self.root, action, blocked);
            if cancel {
                self.confirm = None;
            } else if apply && !blocked {
                self.write_errors.remove(&self.root);
                self.submitted = self.confirm.take();
            }
            return None;
        }
        if matches!(self.view, View::Checkpoints(_)) {
            ui.add_enabled(
                chat.session.policy != crate::Policy::Auto,
                Checkbox::new(
                    &mut chat.checkpoint,
                    "Checkpoint before each approved shell",
                ),
            );
            ui.weak("This chat until restart. Shared local plaintext. Text that Git doesn’t ignore · 128 KiB/file · 4 MiB total. Hidden, private, sensitive-name and build files skipped. Not a full backup.");
            ui.separator();
        }
        if let Some(Ok(Data::Status(branch, changes))) = &self.data
            && !changes.is_empty()
        {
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
            ui.horizontal(|ui| {
                if self.view != View::Git {
                    let count_width = ui
                        .painter()
                        .layout_no_wrap(status.clone(), FontId::proportional(13.), c.muted)
                        .size()
                        .x;
                    ui.label(crate::ui::name_galley(
                        ui.painter(),
                        branch,
                        ui.available_width() - count_width - 14.,
                        FontId::proportional(13.),
                        c.ink,
                    ))
                    .on_hover_text(branch);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.weak(status);
                });
            });
            ui.horizontal(|ui| {
                crate::ui::named_input(
                    ui.add(
                        TextEdit::singleline(&mut self.message)
                            .hint_text("Commit message")
                            .margin(vec2(9., 7.))
                            .desired_width((ui.available_width() - 101.).max(60.)),
                    ),
                    "Commit message",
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
                crate::ui::named_input(
                    ui.add(
                        TextEdit::singleline(&mut self.new_branch)
                            .hint_text("New branch")
                            .margin(vec2(9., 7.))
                            .desired_width((ui.available_width() - 101.).max(60.)),
                    ),
                    "New branch",
                );
                if ui
                    .add_enabled(
                        branch_error(&self.new_branch).is_none(),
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
            if !self.new_branch.is_empty()
                && let Some(error) = branch_error(&self.new_branch)
            {
                ui.colored_label(c.accent, error);
            }
        }
        if !matches!(self.view, View::Web | View::Terminal) {
            ScrollArea::vertical()
                .id_salt(("work", format!("{:?}", self.view)))
                .auto_shrink([false, false])
                .show_named(ui, "workspace", |ui| {
                    ui.set_max_width(ui.available_width() - 5.);
                    match &self.data {
                        None => {
                            ui.weak("Loading…");
                        }
                        Some(Err(e)) => {
                            ui.label(e);
                        }
                        Some(Ok(Data::Points {
                            points,
                            pending,
                            undo,
                        })) => {
                            let note = undo.as_ref().and_then(|plan| plan.as_ref().err());
                            panels::recovery(
                                ui,
                                points,
                                pending.as_ref(),
                                note.map(String::as_str),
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
                        Some(Ok(Data::Files(files, broken))) => {
                            if let Some(reason) = broken {
                                ui.colored_label(
                                    ui.visuals().warn_fg_color,
                                    format!(
                                        "Molt stopped its own reads and checkpoints here. {reason}"
                                    ),
                                );
                                ui.add_space(4.);
                            }
                            if files.is_empty() {
                                ui.add_space(52.);
                                empty_state(
                                    ui,
                                    Icon::Folder,
                                    "Empty folder",
                                    "There are no files to show here.",
                                );
                            }
                            if let View::Files(base) = &self.view {
                                let query = self.filter.to_lowercase();
                                ui.spacing_mut().item_spacing.y = 2.;
                                let mut matched = false;
                                for FileRow {
                                    name,
                                    directory: dir,
                                    bytes,
                                    state,
                                } in files
                                {
                                    if !name.to_lowercase().contains(&query) {
                                        continue;
                                    }
                                    matched = true;
                                    let (full, over) = ui.allocate_exact_size(
                                        vec2(ui.available_width(), 28.),
                                        Sense::hover(),
                                    );
                                    let (r, side) = full.split_left_right_at_x(full.right() - 30.);
                                    let hit = ui.interact(
                                        r,
                                        ui.id().with(("file", name)),
                                        Sense::click(),
                                    );
                                    crate::ui::named_button(ui, &hit, name);
                                    let p = ui.painter();
                                    crate::ui::row_fill(ui, &hit, false);
                                    let at = r.left_center() + vec2(11., 0.);
                                    let (glyph, color) = if *dir {
                                        (
                                            Icon::Folder,
                                            if ui.visuals().dark_mode {
                                                Color32::from_rgb(170, 148, 242)
                                            } else {
                                                Color32::from_rgb(109, 77, 184)
                                            },
                                        )
                                    } else {
                                        (Icon::File, c.muted)
                                    };
                                    art::icon(p, at, glyph, color);
                                    let end = bytes.map_or(r.right() - 6., |bytes| {
                                        p.text(
                                            r.right_center() - vec2(6., 0.),
                                            Align2::RIGHT_CENTER,
                                            panels::file_size(bytes),
                                            FontId::proportional(12.),
                                            c.faint,
                                        )
                                        .left()
                                            - 12.
                                    });
                                    crate::ui::name_line(
                                        p,
                                        r.left_center() + vec2(26., 0.),
                                        end - r.left() - 26.,
                                        name,
                                        FontId::proportional(13.),
                                        c.ink,
                                    );
                                    let near = over.contains_pointer() || hit.has_focus();
                                    if private::lock(ui, side, name, state, near, blocked) {
                                        self.confirm = Some(Action::Private(Mark {
                                            path: base.join(name),
                                            folder: *dir,
                                            private: *state == private::State::Shared,
                                            back: self.view.clone(),
                                        }));
                                    }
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
                                    ui.add_space(52.);
                                    empty_state(
                                        ui,
                                        Icon::Search,
                                        "No matching files or folders",
                                        "Try another filter.",
                                    );
                                }
                            }
                        }
                        Some(Ok(Data::Status(_, changes))) => {
                            if changes.is_empty() {
                                ui.add_space(58.);
                                empty_state(
                                    ui,
                                    Icon::Check,
                                    "Nothing to commit",
                                    "Working tree clean",
                                );
                            }
                            for (code, path) in changes {
                                if let Some(action) = panels::status_row(ui, code, path, blocked) {
                                    self.confirm = Some(action);
                                }
                            }
                        }
                        Some(Ok(Data::Preview(text, state))) => {
                            let View::Preview(path) = &self.view else {
                                return;
                            };
                            if text.is_empty() {
                                ui.weak("This file is empty.");
                            }
                            ui.horizontal(|ui| {
                                if !text.is_empty()
                                    && chat.session.policy != crate::Policy::ChatOnly
                                    && ui.button("Add text to draft").clicked()
                                {
                                    attach = Some(format!(
                                        "\nFile: {}\n```\n{text}\n```\n",
                                        path.display()
                                    ));
                                }
                                if let Some(private) = private::button(ui, state, blocked) {
                                    self.confirm = Some(Action::Private(Mark {
                                        path: path.clone(),
                                        folder: false,
                                        private,
                                        back: self.view.clone(),
                                    }));
                                }
                            });
                            private::note(ui, state);
                            ui.add(
                                Label::new(RichText::new(text).monospace().size(12.))
                                    .selectable(true)
                                    .wrap(),
                            );
                        }
                        Some(Ok(Data::Text(text))) => {
                            if text.is_empty() {
                                ui.add_space(58.);
                                let (title, detail) = match self.view {
                                    View::Diff(true) => (
                                        "No staged changes",
                                        "Stage a file or a hunk to review it here.",
                                    ),
                                    View::Diff(false) => {
                                        ("No working diff", "Status also lists untracked files.")
                                    }
                                    _ => ("Nothing to display", "This view is empty."),
                                };
                                empty_state(ui, Icon::Code, title, detail);
                            }
                            if self.view == View::Branches {
                                ui.spacing_mut().item_spacing.y = 2.;
                                for line in text.lines() {
                                    let branch = line.trim();
                                    let active = branch.starts_with('*');
                                    if ui
                                        .add_enabled_ui(!active, |ui| {
                                            crate::ui::panels::item(
                                                ui,
                                                branch.trim_start_matches("* "),
                                                "",
                                                active,
                                            )
                                            .on_hover_text(branch)
                                            .on_disabled_hover_text(branch)
                                            .clicked()
                                        })
                                        .inner
                                    {
                                        self.confirm = Some(Action::Git(vec![
                                            "switch".into(),
                                            "--".into(),
                                            branch.into(),
                                        ]))
                                    }
                                }
                            } else if let View::Diff(staged) = self.view {
                                diff_ui::show(ui, text, staged, blocked, &mut self.confirm);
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
        // The reader may answer within the first call or a later one, as in the window.
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while bench.branch.is_empty() {
            assert!(std::time::Instant::now() < deadline, "no branch hint");
            bench.branch_hint(&Context::default(), &root);
            thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(bench.branch, "ui/picker");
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
