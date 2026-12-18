//! Desktop-only, opt-in, bounded local recovery. No data enters model history.
use super::{repository, run};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Read, Write},
    path::{Component, Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

const FILE: u64 = 128 * 1024;
const CAP: usize = 4 * 1024 * 1024;
const STALE: &str = "File changed since the command. No restore; inspect your newer edits first.";
#[derive(Clone, Serialize, Deserialize, Debug, PartialEq, Eq)]
struct Image {
    text: String,
    mode: u32,
}
#[derive(Clone, Serialize, Deserialize, Debug, PartialEq, Eq)]
pub(crate) struct Change {
    pub path: PathBuf,
    before: Image,
    after: Option<Image>,
}
#[derive(Serialize, Deserialize, Debug)]
pub(crate) struct Point {
    pub label: String,
    pub when: u64,
    pub files: Vec<Change>,
    pub skipped: usize,
}
#[derive(Serialize, Deserialize)]
struct Journal {
    root: PathBuf,
    points: Vec<Point>,
}
pub(crate) struct Capture {
    root: PathBuf,
    file: PathBuf,
    label: String,
    before: Vec<(PathBuf, Image)>,
    pending: PathBuf,
    skipped: usize,
}
fn fail(e: io::Error) -> String {
    format!("Checkpoint: {e}")
}
fn eligible(path: &Path) -> bool {
    let Some(name) = path.to_str() else {
        return false;
    };
    if name.is_empty() || name.chars().any(|c| c.is_control() || c == ':') || path.is_absolute() {
        return false;
    }
    for component in path.components() {
        let Component::Normal(part) = component else {
            return false;
        };
        let part = part.to_string_lossy().to_ascii_lowercase();
        if part.starts_with('.')
            || matches!(
                part.as_str(),
                "build"
                    | "target"
                    | "dist"
                    | "node_modules"
                    | "vendor"
                    | "__pycache__"
                    | "env"
                    | "id_rsa"
                    | "id_ed25519"
            )
            || [
                "secret",
                "credential",
                "password",
                "token",
                "private_key",
                "api_key",
            ]
            .iter()
            .any(|word| part.contains(word))
            || [
                ".pem",
                ".env",
                ".key",
                ".p12",
                ".pfx",
                ".keystore",
                ".der",
                ".jks",
            ]
            .iter()
            .any(|ext| part.ends_with(ext))
        {
            return false;
        }
    }
    true
}
fn linked(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    meta.is_symlink()
}
fn checked(root: &Path, path: &Path) -> Result<PathBuf, String> {
    if !eligible(path) || root.canonicalize().as_deref().ok() != Some(root) {
        return Err("Unsafe checkpoint path.".into());
    }
    let mut dir = root.to_owned();
    for part in path.parent().ok_or(STALE)?.components() {
        dir.push(part);
        let meta = dir.symlink_metadata().map_err(fail)?;
        if linked(&meta) || !meta.is_dir() {
            return Err("Linked or missing parent folder.".into());
        }
    }
    if dir.canonicalize().map_err(fail)? != dir {
        return Err("Project path changed.".into());
    }
    Ok(root.join(path))
}
fn image(full: &Path) -> Result<Option<Image>, String> {
    let meta = match full.symlink_metadata() {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(fail(e)),
    };
    if !meta.is_file() || linked(&meta) || meta.len() > FILE {
        return Err("Not a small regular file.".into());
    }
    #[cfg(unix)]
    let mode = {
        use std::os::unix::fs::MetadataExt;
        if meta.nlink() != 1 || meta.mode() & 0o7000 != 0 {
            return Err("Special file.".into());
        }
        meta.mode() & 0o777
    };
    #[cfg(not(unix))]
    let mode = meta.permissions().readonly() as u32;
    let mut text = String::new();
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    options
        .open(full)
        .map_err(fail)?
        .take(FILE + 1)
        .read_to_string(&mut text)
        .map_err(fail)?;
    if text.len() as u64 > FILE
        || text.contains('\0')
        || text
            .lines()
            .any(|line| line.starts_with("-----BEGIN ") && line.ends_with("PRIVATE KEY-----"))
    {
        return Err("Not UTF-8 text.".into());
    }
    Ok(Some(Image { text, mode }))
}
fn location(root: &Path, store: &Path) -> Result<PathBuf, String> {
    let dir = store.canonicalize().map_err(fail)?;
    if dir.starts_with(root)
        || root.starts_with(&dir)
        || linked(&store.symlink_metadata().map_err(fail)?)
    {
        return Err("Checkpoint storage must be outside the project.".into());
    }
    let key = Sha256::digest(root.to_str().ok_or("Unsupported project path")?.as_bytes());
    Ok(dir.join(format!("checkpoints-{key:x}.json")))
}
fn journal(root: &Path, file: &Path) -> Result<Journal, String> {
    match file.symlink_metadata() {
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            return Ok(Journal {
                root: root.to_owned(),
                points: vec![],
            });
        }
        Ok(m) if m.is_file() && !linked(&m) && m.len() <= 32 * 1024 * 1024 => (),
        _ => return Err("Cannot open checkpoint journal safely.".into()),
    }
    let data: Journal = read_json(file)?;
    if data.root != root || data.points.len() > 8 {
        return Err("Checkpoint journal does not match project.".into());
    }
    Ok(data)
}
pub(super) fn load(root: &Path, store: &Path) -> Result<Vec<Point>, String> {
    Ok(journal(root, &location(root, store)?)?.points)
}
fn read_json<T: serde::de::DeserializeOwned>(file: &Path) -> Result<T, String> {
    let meta = file.symlink_metadata().map_err(fail)?;
    let max = 32 * 1024 * 1024;
    if !meta.is_file() || linked(&meta) || meta.len() > max {
        return Err("Invalid checkpoint file.".into());
    }
    let mut data = Vec::new();
    fs::File::open(file)
        .map_err(fail)?
        .take(max + 1)
        .read_to_end(&mut data)
        .map_err(fail)?;
    if data.len() as u64 > max {
        return Err("Checkpoint file too large.".into());
    }
    serde_json::from_slice(&data).map_err(|_| "Invalid checkpoint data.".into())
}

// Never infer an after-image for an interrupted job. The only recovery
// offered for that copy is manual inspection, not a one-click rollback.
#[derive(Serialize, Deserialize)]
pub(super) struct Pending {
    root: PathBuf,
    files: Vec<(PathBuf, Image)>,
}
impl Pending {
    pub(super) fn files(&self) -> impl Iterator<Item = (&Path, &str)> {
        self.files
            .iter()
            .map(|(p, i)| (p.as_path(), i.text.as_str()))
    }
}
pub(super) fn pending(root: &Path, store: &Path) -> Result<Option<Pending>, String> {
    let path = location(root, store)?.with_extension("pending.json");
    if !path.try_exists().map_err(fail)? {
        return Ok(None);
    }
    let image: Pending = read_json(&path)?;
    if image.root != root {
        return Err("Pending copy belongs to another project.".into());
    }
    Ok(Some(image))
}
pub(super) fn forget(root: &Path, store: &Path, interrupted: bool) -> Result<(), String> {
    let file = location(root, store)?;
    let target = if interrupted {
        file.with_extension("pending.json")
    } else {
        file
    };
    fs::remove_file(target).map_err(fail)
}
impl Capture {
    pub(crate) fn begin(
        root: &Path,
        store: &Path,
        label: String,
        stop: &AtomicBool,
    ) -> Result<Self, String> {
        repository(root)?;
        let file = location(root, store)?;
        journal(root, &file)?;
        let pending = file.with_extension("pending.json");
        if pending.try_exists().map_err(fail)? {
            return Err(
                "Inspect and dismiss the interrupted copy in Changes → Recovery first.".into(),
            );
        }
        let mut before = Vec::new();
        let mut bytes = 0;
        let mut skipped = 0;
        let index = run(root, &["ls-files", "--stage", "-z"])?;
        for (n, line) in index.split_terminator('\0').enumerate() {
            if stop.load(Ordering::Relaxed) {
                return Err("Stopped".into());
            }
            if n >= 2048 {
                return Err(
                    "Over 2,048 tracked entries. Disable checkpoints or use a smaller repository."
                        .into(),
                );
            }
            let (entry, name) = line
                .split_once('\t')
                .ok_or("Malformed Git index listing.")?;
            if !entry.ends_with(" 0") {
                return Err("Resolve conflicts before capturing a checkpoint.".into());
            }
            let path = PathBuf::from(name);
            if !entry.starts_with("100") || !eligible(&path) {
                skipped += 1;
                continue;
            }
            let Ok(Some(value)) = checked(root, &path).and_then(|full| image(&full)) else {
                skipped += 1;
                continue;
            };
            bytes += value.text.len();
            if bytes > CAP {
                return Err("Eligible text exceeds the 4 MiB checkpoint limit.".into());
            }
            before.push((path, value));
        }
        if before.is_empty() {
            return Err(
                "No eligible tracked text files. Disable checkpoints or open a different project."
                    .into(),
            );
        }
        if stop.load(Ordering::Relaxed) {
            return Err("Stopped".into());
        }
        let copy = Pending {
            root: root.into(),
            files: before,
        };
        let mut tmp = tempfile::NamedTempFile::new_in(file.parent().ok_or(STALE)?).map_err(fail)?;
        serde_json::to_writer(&mut tmp, &copy).map_err(|e| e.to_string())?;
        tmp.as_file().sync_all().map_err(fail)?;
        tmp.persist_noclobber(&pending).map_err(|e| fail(e.error))?;
        let before = copy.files;
        Ok(Self {
            pending,
            root: root.into(),
            file,
            label,
            before,
            skipped,
        })
    }
    pub(crate) fn finish(self) -> Result<(), String> {
        let mut files = Vec::new();
        let mut skipped = self.skipped;
        let mut bytes = 0;
        for (path, before) in self.before {
            let Ok(after) = checked(&self.root, &path).and_then(|full| image(&full)) else {
                skipped += 1;
                continue;
            };
            if after.as_ref() != Some(&before) {
                bytes += after.as_ref().map_or(0, |i| i.text.len());
                if bytes > CAP {
                    return Err("Post-command text exceeds the 4 MiB checkpoint limit.".into());
                }
                files.push(Change {
                    path,
                    before,
                    after,
                });
            }
        }
        let mut data = journal(&self.root, &self.file)?;
        data.points.insert(
            0,
            Point {
                label: self.label,
                when: molt::now(),
                files,
                skipped,
            },
        );
        data.points.truncate(8);
        let mut total = 0;
        data.points.truncate(
            data.points
                .iter()
                .take_while(|point| {
                    total += point
                        .files
                        .iter()
                        .map(|c| c.before.text.len() + c.after.as_ref().map_or(0, |i| i.text.len()))
                        .sum::<usize>();
                    total <= CAP * 2
                })
                .count(),
        );
        let mut out =
            tempfile::NamedTempFile::new_in(self.file.parent().ok_or(STALE)?).map_err(fail)?;
        serde_json::to_writer(&mut out, &data).map_err(|e| e.to_string())?;
        if out.as_file().metadata().map_err(fail)?.len() > 32 * 1024 * 1024 {
            return Err("Checkpoint encoding too large.".into());
        }
        out.as_file().sync_all().map_err(fail)?;
        out.persist(self.file).map_err(|e| fail(e.error))?;
        fs::remove_file(self.pending).map_err(fail)
    }
}
impl Change {
    pub(super) fn preview(&self) -> String {
        let old = self.before.text.as_str();
        let new = self.after.as_ref().map(|f| f.text.as_str()).unwrap_or("");
        let prefix = old
            .lines()
            .zip(new.lines())
            .take_while(|(a, b)| a == b)
            .count();
        let mut a = old.lines().skip(prefix).collect::<Vec<_>>();
        let mut b = new.lines().skip(prefix).collect::<Vec<_>>();
        while !a.is_empty() && a.last() == b.last() {
            a.pop();
            b.pop();
        }
        let mut s = format!(
            "{} · {} → {}\n",
            self.path.display(),
            old.len(),
            if self.after.is_none() {
                "deleted".into()
            } else {
                format!("{} bytes", new.len())
            }
        );
        if a.is_empty() && b.is_empty() {
            s.push_str("Permissions, line endings or file presence changed.");
        } else {
            s.push_str(&format!("@@ line {} @@\n", prefix + 1));
            for line in a {
                s.push_str("- ");
                s.push_str(line);
                s.push('\n');
            }
            for line in b {
                s.push_str("+ ");
                s.push_str(line);
                s.push('\n');
            }
        }
        s
    }
    pub(super) fn restore(&self, root: &Path, store: &Path) -> Result<(), String> {
        repository(root)?;
        if !load(root, store)?.iter().any(|p| p.files.contains(self)) {
            return Err("Checkpoint expired; refresh.".into());
        }
        let full = checked(root, &self.path)?;
        if image(&full)? != self.after {
            return Err(STALE.into());
        }
        let parent = full.parent().ok_or(STALE)?;
        let mut tmp = tempfile::NamedTempFile::new_in(parent).map_err(fail)?;
        tmp.write_all(self.before.text.as_bytes()).map_err(fail)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            tmp.as_file()
                .set_permissions(fs::Permissions::from_mode(self.before.mode & 0o777))
                .map_err(fail)?;
        }
        #[cfg(not(unix))]
        {
            let mut perms = tmp.as_file().metadata().map_err(fail)?.permissions();
            perms.set_readonly(self.before.mode != 0);
            tmp.as_file().set_permissions(perms).map_err(fail)?;
        }
        tmp.as_file().sync_all().map_err(fail)?;
        if checked(root, &self.path)? != full || image(&full)? != self.after {
            return Err(STALE.into());
        }
        if self.after.is_none() {
            tmp.persist_noclobber(full).map_err(|e| fail(e.error))?;
        } else {
            tmp.persist(full).map_err(|e| fail(e.error))?;
        }
        Ok(())
    }
}
