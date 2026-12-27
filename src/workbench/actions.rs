//! Workbench writes are transient user decisions, never model actions.
use super::{
    changes::Hunk,
    checkpoints::{Change, Undo},
    private::Mark,
    *,
};
#[derive(Debug)]
pub(crate) enum Action {
    Git(Vec<String>),
    Terminal(PathBuf, String),
    Hunk(Hunk),
    Create(Tree, String),
    Remove(Tree, String),
    Restore(Change),
    Undo(Undo),
    Forget { interrupted: bool },
    Private(Mark),
}
pub(crate) enum Effect {
    Refresh(View),
    Created(PathBuf, Tree),
    Removed(Tree),
}
impl Action {
    pub(super) fn heading(&self) -> &'static str {
        match self {
            Self::Terminal(..) => "Run local command?",
            Self::Restore(change) if change.created() => "Delete new file?",
            Self::Restore(_) => "Restore file?",
            Self::Undo(_) => "Undo this turn?",
            Self::Forget { interrupted: true } => "Discard interrupted copy?",
            Self::Forget { interrupted: false } => "Delete saved checkpoints?",
            Self::Private(mark) if mark.private => "Mark as private?",
            Self::Private(_) => "Stop keeping private?",
            Self::Create(..) => "Create worktree?",
            Self::Remove(..) => "Remove clean worktree?",
            Self::Hunk(h) if h.staged => "Unstage selected hunk?",
            Self::Hunk(_) => "Stage selected hunk?",
            Self::Git(_) => "Confirm Git action",
        }
    }
    pub(crate) fn review_hint(&self) -> &'static str {
        match self {
            Self::Terminal(..) => "Review the terminal command first",
            Self::Restore(_) => "Review the file restore first",
            Self::Undo(_) => "Review the undo first",
            Self::Forget { interrupted: true } => "Review the interrupted copy first",
            Self::Forget { interrupted: false } => "Review checkpoint deletion first",
            Self::Private(_) => "Review the private file change first",
            Self::Create(..) | Self::Remove(..) => "Review the worktree action first",
            Self::Git(_) | Self::Hunk(_) => "Review the Git action first",
        }
    }
    pub(super) fn uses_git_hooks(&self) -> bool {
        matches!(
            self,
            Self::Git(_) | Self::Hunk(_) | Self::Create(..) | Self::Remove(..)
        )
    }

    pub(super) fn describe(&self) -> String {
        match self {
            Self::Terminal(_,script) => format!("{} · local terminal\nRuns with your permissions. No timeout, checkpoints or chat sharing.\n\nScript\n{script}",crate::agent::SHELL),
            Self::Git(args) => format!("git {}",serde_json::to_string_pretty(args).unwrap()),
            Self::Hunk(h) => format!("git apply --cached --whitespace=nowarn {}-\n\n{}", if h.staged {"--reverse "}else{""},h.patch),
            Self::Create(tree,head) => format!(
                "Create a worktree and chat from commit {head}. Uncommitted files stay here.\n\nBranch: {}\nDirectory: {}",
                tree.branch(),tree.path().unwrap_or_default().display()
            ),
            Self::Remove(tree,head) => format!(
                "Remove only this clean checkout at {head}. Branch {} and chat history are retained. Clear any unwanted local checkpoints before removing.\n\nReturn to: {}",
                tree.branch(),tree.parent.display()
            ),
            Self::Undo(undo) => undo.describe(),
            Self::Restore(change) if change.created() => format!(
                "Delete {}, which did not exist before this command, from the working folder only. The index is unchanged. Refuses newer edits.\n\n− before / + after\n{}",
                change.path.display(),change.preview()
            ),
            Self::Restore(change) => format!(
                "Restore the earlier version of {} in the working folder only. The index is unchanged. Refuses newer edits.\n\n− before / + after\n{}",
                change.path.display(),change.preview()
            ),
            Self::Private(mark) => mark.describe(),
            Self::Forget{interrupted:true} => "Permanently discard the interrupted pre-command copy. Save any needed text first. Completed checkpoints and project files are unchanged.".into(),
            Self::Forget{interrupted:false} => "Permanently delete completed checkpoints for this folder across all chats. Project files are unchanged.".into(),
        }
    }
    pub(super) fn apply(self, root: &Path, store: Option<&Path>) -> Result<Effect, String> {
        let next = match self {
            Self::Terminal(..) => return Err("Not a workspace write".into()),
            Self::Git(args) => {
                repository(root)?;
                git(root, &args)?;
                if args.first().is_some_and(|a| a == "switch") {
                    View::Branches
                } else {
                    View::Changes
                }
            }
            Self::Hunk(h) => {
                repository(root)?;
                let staged = h.staged;
                h.apply(root)?;
                View::Diff(staged)
            }
            Self::Create(mut tree, head) if tree.parent == root => {
                return Ok(Effect::Created(tree.create(&head)?, tree));
            }
            Self::Create(_, _) => return Err("Wrong worktree parent.".into()),
            Self::Remove(tree, head) => {
                tree.remove(root, &head)?;
                return Ok(Effect::Removed(tree));
            }
            Self::Restore(change) => {
                change.restore(root, store.ok_or("Storage unavailable.")?)?;
                View::Changes
            }
            Self::Undo(undo) => {
                undo.apply(root, store.ok_or("Storage unavailable.")?)?;
                View::Changes
            }
            Self::Private(mark) => mark.apply(root)?,
            Self::Forget { interrupted } => {
                let store = store.ok_or("Storage unavailable.")?;
                checkpoints::forget(root, store, interrupted)?;
                View::Checkpoints(store.to_owned())
            }
        };
        Ok(Effect::Refresh(next))
    }
}

pub(crate) struct Write {
    pub root: PathBuf,
    other: Option<PathBuf>,
    rx: mpsc::Receiver<Result<Effect, String>>,
    handle: thread::JoinHandle<()>,
}
pub(crate) fn overlaps(a: &Path, b: &Path) -> bool {
    !a.as_os_str().is_empty() && !b.as_os_str().is_empty() && (a.starts_with(b) || b.starts_with(a))
}
impl Write {
    pub fn touches(&self, path: &Path) -> bool {
        overlaps(path, &self.root) || self.other.as_ref().is_some_and(|p| overlaps(p, path))
    }
    pub fn start(ctx: &Context, root: PathBuf, store: Option<PathBuf>, action: Action) -> Self {
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        let source = root.clone();
        let other = match &action {
            Action::Create(t, _) => t.path().ok(),
            Action::Remove(t, _) => Some(t.parent.clone()),
            _ => None,
        };
        let handle = thread::spawn(move || {
            let _ = tx.send(action.apply(&source, store.as_deref()));
            ctx.request_repaint();
        });
        Self {
            root,
            other,
            rx,
            handle,
        }
    }
    pub fn poll(&self) -> Option<Result<Effect, String>> {
        match self.rx.try_recv() {
            Ok(effect) => Some(effect),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(_) => Some(Err("Workspace worker stopped.".into())),
        }
    }
    pub fn finish(self) -> Option<Result<Effect, String>> {
        let _ = self.handle.join();
        self.rx.try_recv().ok()
    }
}
