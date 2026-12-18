//! Only stage a hunk from a fresh, unchanged, regular text-file diff.
use super::{invoke, run};
use std::path::Path;

pub(super) fn conflict(xy: &str) -> bool {
    matches!(xy, "DD" | "AU" | "UD" | "UA" | "DU" | "AA" | "UU")
}

pub(super) fn diff(root: &Path, staged: bool) -> Result<String, String> {
    let mut args = vec![
        "diff",
        "--no-renames",
        "--no-ext-diff",
        "--no-textconv",
        "--no-color",
        "--src-prefix=a/",
        "--dst-prefix=b/",
        "--full-index",
        "--no-relative",
        "--unified=3",
    ];
    if staged {
        args.push("--cached");
    }
    args.push("--");
    run(root, &args)
}

pub(super) fn hunks(text: &str) -> Vec<usize> {
    let mut regular = false;
    let mut headers = false;
    let mut hunks = Vec::new();
    for (i, line) in text.lines().enumerate() {
        if line.starts_with("diff ") {
            regular = false;
            headers = false;
        } else if line.starts_with("index ") {
            regular = line.ends_with(" 100644") || line.ends_with(" 100755");
        } else if line.starts_with("+++ ") {
            headers = true;
        } else if regular && headers && line.starts_with("@@ -") {
            hunks.push(i);
        }
    }
    hunks
}
#[derive(Debug)]
pub(crate) struct Hunk {
    pub staged: bool,
    pub patch: String,
    original: String,
}
impl Hunk {
    pub(super) fn select(text: &str, at: usize, staged: bool) -> Option<Self> {
        if !hunks(text).contains(&at) {
            return None;
        }
        let lines: Vec<_> = text.split_inclusive('\n').collect();
        let start = lines[..at]
            .iter()
            .rposition(|l| l.starts_with("diff --git "))?;
        let header = lines[start..at]
            .iter()
            .take_while(|l| !l.starts_with("@@ "))
            .copied()
            .collect::<String>();
        let body = lines[at + 1..]
            .iter()
            .take_while(|l| !l.starts_with("@@ ") && !l.starts_with("diff "))
            .copied()
            .collect::<String>();
        Some(Self {
            staged,
            patch: format!("{header}{}{body}", lines[at]),
            original: text.to_owned(),
        })
    }
    pub(super) fn apply(self, root: &Path) -> Result<(), String> {
        if diff(root, self.staged)? != self.original {
            return Err("Diff changed. Refresh and review the new hunk.".into());
        }
        let mut args = vec![
            "apply".into(),
            "--cached".into(),
            "--whitespace=nowarn".into(),
        ];
        if self.staged {
            args.push("--reverse".into());
        }
        args.push("-".into());
        invoke(root, &args, Some(self.patch.into_bytes())).map(|_| ())
    }
}
