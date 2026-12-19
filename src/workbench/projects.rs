//! Managed tasks are siblings of the source checkout, never subdirectories.
use super::{repository, run};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct Tree {
    pub parent: PathBuf,
    pub task: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<Origin>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct Origin {
    branch: String,
    base: String,
}
impl Tree {
    pub fn branch(&self) -> String {
        format!("molt/{}", self.task)
    }
    pub fn path(&self) -> Result<PathBuf, String> {
        if self.task.len() > 48
            || !self.task.starts_with(|c: char| c.is_ascii_alphanumeric())
            || !self
                .task
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
        {
            return Err(
                "Use 1–48 letters, numbers, - or _, starting with a letter or number.".into(),
            );
        }
        let container = self
            .parent
            .parent()
            .ok_or("No sibling directory available.")?;
        let repo = self
            .parent
            .file_name()
            .and_then(|x| x.to_str())
            .ok_or("Invalid project name.")?;
        Ok(container.join(format!("{repo}-molt-{}", self.task)))
    }
    // Git for Windows does not consistently handle verbatim paths (\\?\).
    // Both mutations run from the verified parent, with a single sibling name.
    fn relative(&self) -> Result<String, String> {
        let path = self.path()?;
        let name = path
            .file_name()
            .and_then(|p| p.to_str())
            .ok_or("Invalid worktree path")?;
        Ok(format!("../{name}"))
    }
    pub fn create(&mut self, head: &str) -> Result<PathBuf, String> {
        repository(&self.parent)?;
        let target = self.path()?;
        if target.try_exists().map_err(|e| e.to_string())? || target.symlink_metadata().is_ok() {
            return Err("Task directory already exists. Pick a different task.".into());
        }
        if commit(&self.parent)? != head {
            return Err("HEAD changed. Refresh before creating a worktree.".into());
        }
        // Detached HEAD and pre-inbox assignments have no known parent ref.
        self.origin = run(&self.parent, &["symbolic-ref", "--quiet", "HEAD"])
            .ok()
            .map(|name| Origin {
                branch: name.trim_end().to_owned(),
                base: head.to_owned(),
            });
        run(
            &self.parent,
            &[
                "worktree",
                "add",
                "-b",
                &self.branch(),
                "--",
                &self.relative()?,
                head,
            ],
        )?;
        let actual = target.canonicalize().map_err(|e| e.to_string())?;
        self.validate(&actual)?;
        Ok(actual)
    }
    fn validate(&self, root: &Path) -> Result<(), String> {
        if self.path()? != root || root == self.parent {
            return Err("Worktree path does not match assignment.".into());
        }
        repository(&self.parent)?;
        repository(root)?;
        let common = |p: &Path| -> Result<PathBuf, String> {
            let path = run(
                p,
                &["rev-parse", "--path-format=absolute", "--git-common-dir"],
            )?;
            Path::new(path.trim_end_matches(['\r', '\n']))
                .canonicalize()
                .map_err(|e| e.to_string())
        };
        if !root
            .join(".git")
            .symlink_metadata()
            .is_ok_and(|m| m.is_file())
            || common(root)? != common(&self.parent)?
            || run(root, &["symbolic-ref", "--quiet", "HEAD"])?.trim_end()
                != format!("refs/heads/{}", self.branch())
        {
            return Err(
                "The checked-out branch or repository changed. No cleanup performed.".into(),
            );
        }
        Ok(())
    }
    pub fn merged_tip(&self, root: &Path) -> Result<String, String> {
        let origin = self.origin.as_ref().ok_or("Unknown parent branch")?;
        if !origin.branch.starts_with("refs/heads/")
            || origin.branch == format!("refs/heads/{}", self.branch())
        {
            return Err("Unknown parent branch".into());
        }
        self.validate(root)?;
        let tip = commit(root)?;
        if tip == origin.base {
            return Err("No task commits".into());
        }
        // A reset to an older ancestor of the base isn't a completed task.
        let base = commit_id(&origin.base)?;
        let parent = commit_id(&run(
            root,
            &["show-ref", "--verify", "--hash", &origin.branch],
        )?)?;
        for (from, to) in [(&base, &tip), (&tip, &parent)] {
            run(
                root,
                &[
                    "--no-replace-objects",
                    "merge-base",
                    "--is-ancestor",
                    from,
                    to,
                ],
            )?;
        }
        if !run(
            root,
            &[
                "status",
                "--porcelain=v1",
                "--untracked-files=normal",
                "--ignore-submodules=none",
            ],
        )?
        .is_empty()
        {
            return Err("Uncommitted task changes".into());
        }
        Ok(tip)
    }
    pub fn remove(&self, root: &Path, head: &str) -> Result<(), String> {
        self.validate(root)?;
        if commit(root)? != head {
            return Err("Worktree commit changed. Refresh and review again.".into());
        }
        let unsafe_index = run(root, &["ls-files", "-v", "-z"])?
            .split_terminator('\0')
            .any(|s| !s.starts_with("H "));
        if unsafe_index
            || !run(
                root,
                &[
                    "status",
                    "--porcelain=v1",
                    "--untracked-files=all",
                    "--ignored=matching",
                    "--ignore-submodules=none",
                    "-z",
                ],
            )?
            .is_empty()
        {
            return Err("Not clean. Commit or copy your work, move untracked and ignored files out, resolve conflicts and clear hidden index flags before cleanup. Nothing removed.".into());
        }
        run(
            &self.parent,
            &["worktree", "remove", "--", &self.relative()?],
        )?;
        Ok(())
    }
}
pub(super) fn commit(root: &Path) -> Result<String, String> {
    let head = run(root, &["rev-parse", "--verify", "HEAD^{commit}"])?;
    commit_id(&head)
}
fn commit_id(head: &str) -> Result<String, String> {
    let head = head.trim_end();
    if !matches!(head.len(), 40 | 64) || !head.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("A committed HEAD is required.".into());
    }
    Ok(head.to_owned())
}
