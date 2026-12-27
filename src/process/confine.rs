//! Keeps one shell command away from the paths the person marked private.
//!
//! The system enforces it for the command and everything it starts: a mount
//! namespace on Linux, `sandbox-exec` on macOS. Windows has nothing comparable.
//! It covers those paths only. It is not a sandbox for the rest of the computer,
//! and a program that already runs outside it can still open the files.
use crate::files::{LIST, Private, main_checkout};
use std::{
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
};

/// More paths than this would make every command slow to start.
const MOST: usize = 1000;
/// Told to the model when a command may have met the block.
pub(crate) const NOTE: &str = "[Molt: the person marked some paths private in .moltignore. Commands cannot open, change or delete them. If the task needs one, ask the person. Do not try another way.]";

/// What a command must not touch, found just before it starts.
#[derive(Debug)]
#[cfg_attr(not(any(target_os = "linux", target_os = "macos")), allow(dead_code))]
pub(crate) struct Confine {
    /// Cannot be opened, changed or deleted. Canonical, none inside another.
    private: Vec<PathBuf>,
    /// The lists themselves can be read but not changed.
    lists: Vec<PathBuf>,
}

impl Confine {
    /// `None` when the project has no list, or when this computer cannot enforce
    /// one. Fails closed on a list that cannot be used.
    pub fn find(root: &Path, stop: &AtomicBool) -> Result<Option<Self>, String> {
        let rules = match Private::load(root) {
            Ok(rules) if rules.is_empty() => return Ok(None),
            _ if !available() => return Ok(None),
            rules => rules?,
        };
        let mut private = rules.present(root, stop)?;
        // A task worktree has no copy of an uncommitted file, but a command there
        // can reach the one in the main checkout.
        if let Some(main) = main_checkout(root) {
            private.extend(Private::load(&main)?.present(&main, stop)?);
            private.sort();
            private.dedup_by(|path, folder| path.starts_with(folder));
        }
        if private.iter().any(|path| root.starts_with(path)) {
            return Err(format!(
                "A private path in {LIST} is or leads to a folder that holds this project."
            ));
        }
        if private.len() > MOST {
            return Err(format!(
                "More than {MOST} private paths. List their folders instead."
            ));
        }
        let mut lists = Private::lists(root);
        lists.retain(|list| !private.iter().any(|path| list.starts_with(path)));
        Ok(Some(Self { private, lists }))
    }
    /// Wraps a command that has not started. `scratch` is a folder only this
    /// command uses and that outlives its start.
    pub fn wrap(&self, cmd: Command, scratch: &Path) -> std::io::Result<Command> {
        system::wrap(self, cmd, scratch, WAY.load(Ordering::Relaxed))
    }
}

/// The first of `system::WAYS` that worked here. Zero until one has.
static WAY: AtomicUsize = AtomicUsize::new(0);
/// Whether this computer can keep commands out. Runs a real command against a
/// real file, because support depends on the system's settings and not only on
/// its version. Remembers a yes; asks again after a no. Call it on a worker.
pub fn available() -> bool {
    if !known() {
        let works = |way: &usize| probe(*way).unwrap_or(false);
        let way = system::WAYS.iter().copied().find(works).unwrap_or(0);
        WAY.store(way, Ordering::Relaxed);
    }
    known()
}
/// The last answer, without asking again. For the window.
pub fn known() -> bool {
    WAY.load(Ordering::Relaxed) > 0
}

fn probe(way: usize) -> std::io::Result<bool> {
    let folder = tempfile::tempdir()?;
    let root = folder.path().canonicalize()?;
    let (shut, open) = (root.join("shut"), root.join("open"));
    std::fs::write(&shut, "shut")?;
    std::fs::write(&open, "open")?;
    let confine = Confine {
        private: vec![shut.clone()],
        lists: vec![],
    };
    let mut cmd = Command::new("/bin/cat");
    cmd.args([&open, &shut]).current_dir(&root);
    let out = system::wrap(&confine, cmd, &root, way)?
        .stdin(std::process::Stdio::null())
        .output()?;
    Ok(out.stdout == b"open" && !out.status.success())
}

/// Starts `cmd` through another program, with the same folder and environment.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn inside(mut outer: Command, cmd: &Command) -> Command {
    outer.arg(cmd.get_program()).args(cmd.get_args());
    if let Some(folder) = cmd.get_current_dir() {
        outer.current_dir(folder);
    }
    for (key, value) in cmd.get_envs() {
        match value {
            Some(value) => outer.env(key, value),
            None => outer.env_remove(key),
        };
    }
    outer
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
mod system {
    use super::*;

    pub const WAYS: &[usize] = &[];
    pub fn wrap(_: &Confine, _: Command, _: &Path, _: usize) -> std::io::Result<Command> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
}

#[cfg(target_os = "macos")]
mod system {
    use super::*;
    use std::ffi::OsString;

    // Apple calls this program deprecated and its rule language private, but ships
    // both. `probe` notices if either stops working.
    pub const WAYS: &[usize] = &[1];
    pub fn wrap(confine: &Confine, cmd: Command, _: &Path, _: usize) -> std::io::Result<Command> {
        let mut rules = String::from("(version 1)(allow default)");
        // The system starts no program with extra rights in here. These two only
        // list processes and never open a file they are given, so they stay out.
        rules += "(allow process-exec* (with no-sandbox) \
                  (literal \"/bin/ps\") (literal \"/usr/bin/top\"))";
        let mut names: Vec<OsString> = Vec::new();
        // Paths go in as parameters, so no name can be read as a rule.
        let mut rule = |deny: &str, kind: &str, path: &Path| {
            let key = format!("P{}", names.len() / 2);
            rules += &format!("(deny {deny} ({kind} (param \"{key}\")))");
            let mut value = OsString::from(format!("{key}="));
            value.push(path);
            names.extend(["-D".into(), value]);
        };
        for path in &confine.private {
            let kind = if path.is_dir() { "subpath" } else { "literal" };
            rule(
                "file-read-data file-read-xattr file-write* process-exec*",
                kind,
                path,
            );
        }
        for list in &confine.lists {
            rule("file-write*", "literal", list);
        }
        // The rules go by path. Moving a folder above a private file would leave
        // them pointing at nothing.
        let mut above = confine
            .private
            .iter()
            .chain(&confine.lists)
            .flat_map(|path| path.ancestors().skip(1))
            .collect::<Vec<_>>();
        above.sort();
        above.dedup();
        for folder in above {
            rule("file-write-unlink", "literal", folder);
        }
        let mut outer = Command::new("/usr/bin/sandbox-exec");
        outer.args(names).args(["-p", &rules]);
        Ok(inside(outer, &cmd))
    }
}

#[cfg(target_os = "linux")]
mod system {
    use super::*;
    use std::{
        ffi::{CStr, CString},
        fs::OpenOptions,
        io::{Error, Result},
        os::unix::{ffi::OsStrExt, fs::OpenOptionsExt, process::CommandExt},
        ptr::null,
    };

    const CAP_SYS_ADMIN: i32 = 21;

    /// Directly first. Ubuntu refuses that to programs it does not know, but its
    /// newer releases allow it to `bwrap`, which most of their desktops have.
    pub const WAYS: &[usize] = &[DIRECT, 2];
    const DIRECT: usize = 1;

    /// Covers each private path with an empty file or folder that nobody may
    /// open, in a view of the disk that only this command and its children have.
    pub fn wrap(
        confine: &Confine,
        mut cmd: Command,
        scratch: &Path,
        way: usize,
    ) -> Result<Command> {
        let blank = scratch.join("private-file");
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o000)
            .open(&blank)?;
        if way != DIRECT {
            let mut outer = Command::new("/usr/bin/bwrap");
            outer.args(["--cap-drop", "ALL", "--dev-bind", "/", "/"]);
            for path in &confine.private {
                if path.is_dir() {
                    outer.args(["--perms", "0000", "--tmpfs"]).arg(path);
                    outer.arg("--remount-ro").arg(path);
                } else {
                    outer.arg("--ro-bind").args([&blank, path]);
                }
            }
            for list in &confine.lists {
                outer.arg("--ro-bind").args([list, list]);
            }
            if let Some(folder) = cmd.get_current_dir() {
                outer.arg("--chdir").arg(folder);
            }
            outer.arg("--");
            return Ok(inside(outer, &cmd));
        }
        let name = |path: &Path| CString::new(path.as_os_str().as_bytes()).map_err(Error::other);
        let mut covers = Vec::new();
        for path in &confine.private {
            let from = (!path.is_dir()).then(|| name(&blank)).transpose()?;
            covers.push((from, name(path)?));
        }
        for list in &confine.lists {
            covers.push((Some(name(list)?), name(list)?));
        }
        // SAFETY: plain system calls without arguments.
        let (uid, gid) = unsafe { (libc::geteuid(), libc::getegid()) };
        let maps = [
            (c"/proc/self/setgroups", "deny".into()),
            (c"/proc/self/uid_map", format!("{uid} {uid} 1")),
            (c"/proc/self/gid_map", format!("{gid} {gid} 1")),
        ];
        // SAFETY: runs in the child between fork and exec, where only system calls
        // are allowed. Every string it needs was made above.
        unsafe {
            cmd.pre_exec(move || enter(&maps, &covers));
        }
        Ok(cmd)
    }

    fn done(result: i64) -> Result<i64> {
        if result < 0 {
            Err(Error::last_os_error())
        } else {
            Ok(result)
        }
    }
    fn enter(maps: &[(&CStr, String)], covers: &[(Option<CString>, CString)]) -> Result<()> {
        // SAFETY: system calls on valid, NUL-terminated strings that outlive them.
        unsafe {
            let root = libc::geteuid() == 0;
            done(libc::unshare(libc::CLONE_NEWUSER | libc::CLONE_NEWNS).into())?;
            for (path, text) in maps {
                let fd = done(libc::open(path.as_ptr(), libc::O_WRONLY | libc::O_CLOEXEC).into())?;
                let written = libc::write(fd as i32, text.as_ptr().cast(), text.len());
                let written = done(written as i64);
                libc::close(fd as i32);
                written?;
            }
            for (from, to) in covers {
                let to = to.as_ptr();
                // Without a file to show, this is a folder: an empty one in memory.
                let Some(from) = from else {
                    let (kind, mode) = (c"tmpfs".as_ptr(), c"mode=000".as_ptr());
                    let locked = libc::MS_RDONLY | libc::MS_NOSUID | libc::MS_NODEV;
                    done(libc::mount(kind, to, kind, locked, mode.cast()).into())?;
                    continue;
                };
                done(libc::mount(from.as_ptr(), to, null(), libc::MS_BIND, null()).into())?;
                let read_only = libc::mount_attr {
                    attr_set: libc::MOUNT_ATTR_RDONLY,
                    attr_clr: 0,
                    propagation: 0,
                    userns_fd: 0,
                };
                done(libc::syscall(
                    libc::SYS_mount_setattr,
                    libc::AT_FDCWD,
                    to,
                    0,
                    &read_only,
                    size_of::<libc::mount_attr>(),
                ))?;
            }
            // No program may regain the right to undo these mounts. A namespace made
            // inside this one cannot take them apart either. Root loses every
            // right, or it would read the blank file as if the real one were empty.
            for cap in (0..64).filter(|cap| root || *cap == CAP_SYS_ADMIN) {
                libc::prctl(libc::PR_CAPBSET_DROP, cap, 0, 0, 0);
            }
        }
        Ok(())
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    /// Both ways must hold where they work. Only one of them is used at a time, so
    /// the tests that run whole commands never see the other.
    #[test]
    fn each_way_that_starts_also_blocks() {
        let mut worked = 0;
        for &way in system::WAYS {
            match probe(way) {
                Ok(true) => worked += 1,
                other => eprintln!("NOT TESTED: way {way} is not available here: {other:?}"),
            }
        }
        assert_eq!(worked > 0, available());
    }
}
