//! The native Git subset has no free-form argv, repository discovery or shell.
use super::{LIMIT, checked, linked, number, read};
use crate::{process::capture, provider::executable};
use std::{
    fs,
    path::Path,
    process::Command,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

#[derive(Debug)]
pub struct Query(Kind);
#[derive(Debug)]
enum Kind {
    Status { branch: bool },
    Branches { current: bool, all: bool },
    Diff { stat: bool, cached: bool },
    Log(usize),
    Show(String),
}

// No options, revision expressions, paths, ranges, reflogs or object selectors.
fn revision(s: &str) -> bool {
    s.len() <= 128
        && s.starts_with(|c: char| c.is_ascii_alphanumeric())
        && !s.contains("..")
        && !s.ends_with(['.', '/'])
        && !s.ends_with(".lock")
        && s.split('/').all(|p| !p.is_empty() && !p.starts_with('.'))
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_./-".contains(&c))
}

const UNSAFE: &str = "Native Git reads require a self-contained repository at the project root without links, includes or process filters.";

// Git can open files independently of the host. Refuse redirected metadata,
// linked worktrees, alternates and external clean/process filter definitions.
fn repository(root: &Path, stop: &AtomicBool) -> Result<(), String> {
    let dir = checked(root, Path::new(".git"))?;
    if !dir.is_dir() {
        return Err(UNSAFE.into());
    }
    let mut pending = vec![dir];
    let mut count = 0;
    while let Some(path) = pending.pop() {
        for entry in fs::read_dir(path).map_err(|_| UNSAFE)? {
            count += 1;
            if count > 65536 || stop.load(Ordering::Relaxed) {
                return Err(UNSAFE.into());
            }
            let entry = entry.map_err(|_| UNSAFE)?;
            let meta = entry.metadata().map_err(|_| UNSAFE)?;
            if linked(&meta)
                || !(meta.is_file() || meta.is_dir())
                || matches!(
                    entry
                        .file_name()
                        .to_string_lossy()
                        .to_ascii_lowercase()
                        .as_str(),
                    "commondir" | "alternates" | "http-alternates" | "config.worktree"
                )
            {
                return Err(UNSAFE.into());
            }
            if meta.is_dir() {
                pending.push(entry.path());
            }
        }
    }
    let config = read(root, Path::new(".git/config"), LIMIT)?.to_ascii_lowercase();
    if [
        "[include",
        "[filter",
        "[extensions",
        "promisor",
        "partialclone",
        "alternaterefscommand",
        "orderfile",
    ]
    .iter()
    .any(|key| config.contains(key))
    {
        return Err(UNSAFE.into());
    }
    Ok(())
}

impl Query {
    pub(super) fn parse(args: &[&str]) -> Option<Self> {
        Some(Self(match args {
            ["status", "--short"] => Kind::Status { branch: false },
            ["diff"]
            | ["diff", "--stat"]
            | ["diff", "--cached"]
            | ["diff", "--stat", "--cached"]
            | ["diff", "--cached", "--stat"] => Kind::Diff {
                stat: args.contains(&"--stat"),
                cached: args.contains(&"--cached"),
            },
            ["log", "--oneline", "-n", n] => Kind::Log(number(n)?.min(1000)),
            ["show", "--stat", rev] if revision(rev) => Kind::Show(rev.to_string()),
            _ => return None,
        }))
    }
    pub(super) fn parse_plan(args: &[&str]) -> Option<Self> {
        Some(Self(match args {
            ["status"] | ["status", "-s"] => Kind::Status { branch: false },
            ["status", "-sb"] | ["status", "--short", "-b" | "--branch"] => {
                Kind::Status { branch: true }
            }
            ["branch"] | ["branch", "--list" | "--show-current" | "-a" | "--all"] => {
                Kind::Branches {
                    current: args.contains(&"--show-current"),
                    all: args.contains(&"-a") || args.contains(&"--all"),
                }
            }
            ["log", "--oneline"] => Kind::Log(20),
            ["log", "--oneline", n] | ["log", n, "--oneline"] => {
                Kind::Log(number(n.strip_prefix('-')?)?.min(1000))
            }
            _ => return None,
        }))
    }
    pub(super) fn run(self, root: &Path, stop: &AtomicBool) -> Result<String, String> {
        repository(root, stop)?;
        let mut cmd = Command::new(executable("git")?);
        let null = if cfg!(windows) { "NUL" } else { "/dev/null" };
        cmd.current_dir(root)
            .env_clear()
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", null)
            .env("GIT_ATTR_NOSYSTEM", "1")
            .env("GIT_NO_LAZY_FETCH", "1")
            .env("GIT_ALLOW_PROTOCOL", "")
            .env("GIT_TERMINAL_PROMPT", "0")
            .args([
                "--no-pager",
                "--no-optional-locks",
                "--no-replace-objects",
                "--git-dir=.git",
                "--work-tree=.",
            ]);
        for setting in [
            "core.fsmonitor=false",
            "core.hooksPath=.git/HEAD",
            "core.untrackedCache=false",
            "core.splitIndex=false",
            "diff.autoRefreshIndex=false",
            "color.ui=false",
            "log.showSignature=false",
            "status.submoduleSummary=false",
            "submodule.recurse=false",
        ] {
            cmd.args(["-c", setting]);
        }
        for key in ["core.attributesFile", "core.excludesFile", "mailmap.file"] {
            cmd.arg("-c").arg(format!("{key}={null}"));
        }
        let paths = !matches!(self.0, Kind::Log(_) | Kind::Branches { .. });
        let branch_query = matches!(self.0, Kind::Branches { .. });
        // status has no diff drivers and rejects diff-only flags.
        const DIFF: [&str; 3] = ["--no-ext-diff", "--no-textconv", "--ignore-submodules=all"];
        match self.0 {
            Kind::Branches { current, all } => {
                cmd.arg("branch")
                    .arg(if current { "--show-current" } else { "--list" });
                if all {
                    cmd.arg("--all");
                }
            }
            Kind::Status { branch } => {
                cmd.args([
                    "status",
                    "--short",
                    "--ignore-submodules=all",
                    "--no-renames",
                ]);
                if branch {
                    cmd.arg("--branch");
                }
            }
            Kind::Diff { stat, cached } => {
                cmd.arg("diff").args(DIFF).arg("--no-renames");
                if stat {
                    cmd.arg("--stat");
                }
                if cached {
                    cmd.arg("--cached");
                }
            }
            Kind::Log(n) => {
                cmd.args(["log", "--oneline", "-n"])
                    .arg(n.to_string())
                    .args(DIFF)
                    .arg("--no-notes");
            }
            Kind::Show(rev) => {
                cmd.args([
                    "show",
                    "--stat",
                    "--format=medium",
                    "--no-notes",
                    "--no-renames",
                ])
                .args(DIFF)
                .arg(format!("{rev}^{{commit}}"));
            }
        }
        if !branch_query {
            cmd.arg("--");
        }
        if paths {
            // Exclude before diffing, including cached/deleted files and parents.
            for pattern in [
                ".*", // Also excludes .env* and all hidden parents.
                "*.pem",
                "*.key",
                "id_*",
                "*credentials*",
                "*secret*",
            ] {
                let exclude = format!(":(exclude,glob,icase)**/{pattern}");
                cmd.arg(&exclude).arg(format!("{exclude}/**"));
            }
        }
        let out =
            capture(cmd, None, LIMIT, Duration::from_secs(10), stop).map_err(|e| e.to_string())?;
        if !out.status.success() || out.stdout.contains('\0') {
            return Err("Native Git read unavailable.".into());
        }
        Ok(out.stdout)
    }
}
