//! Desktop-only, opt-in, bounded local recovery. No data enters model history.
use super::{repository, run};
use crate::files::Private;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    io::{self, Read, Write},
    path::{Component, Path, PathBuf},
    sync::{
        Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
};
use uuid::Uuid;
mod undo;
pub(crate) use undo::Undo;
pub(super) use undo::plan;

const FILE: u64 = 128 * 1024;
const CAP: usize = 4 * 1024 * 1024;
const ENTRIES: usize = 2048;
const POINTS: usize = 8;
/// Names kept of files that changed without a copy.
const UNCOPIED: usize = 64;
const STALE: &str = "File changed since the command. No restore; inspect your newer edits first.";
#[derive(Clone, Serialize, Deserialize, Debug, PartialEq, Eq)]
struct Image {
    text: String,
    mode: u32,
}
#[derive(Clone, Serialize, Deserialize, Debug, PartialEq, Eq)]
pub(crate) struct Change {
    pub path: PathBuf,
    /// `None` on either side means that there was no file.
    before: Option<Image>,
    after: Option<Image>,
}
impl Change {
    /// A joined point also keeps files that ended as they began.
    pub fn visible(&self) -> bool {
        self.before != self.after
    }
    fn size(&self) -> usize {
        [&self.before, &self.after]
            .into_iter()
            .flatten()
            .map(|i| i.text.len())
            .sum()
    }
}
#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(from = "Saved", into = "Saved")]
pub(crate) struct Point {
    pub label: String,
    pub when: u64,
    pub files: Vec<Change>,
    pub skipped: usize,
    /// Files that changed but have no copy to go back to.
    pub uncopied: Vec<PathBuf>,
    /// How many earlier commands of the turn this point also holds.
    pub joined: usize,
    /// The chat and the position of the message that started the turn. Never its text.
    turn: Option<(Uuid, usize)>,
    /// Set when this is no command: the person undid that turn.
    undid: Option<(Uuid, usize)>,
    /// Set until that undo is over. Names the files that wait to take their place.
    open: Option<Uuid>,
}
impl Point {
    fn size(&self) -> usize {
        self.files.iter().map(Change::size).sum()
    }
    fn idle(&self) -> bool {
        self.files.is_empty() && self.uncopied.is_empty()
    }
}
/// A point as the journal stores it. Created files are kept apart, so a build
/// that does not know them can still read the rest. Each keeps its place in the
/// list: a joined point can change one file twice, and their order decides
/// whether something else edited it in between.
#[derive(Serialize, Deserialize)]
struct Saved {
    label: String,
    when: u64,
    files: Vec<Edit>,
    skipped: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    turn: Option<(Uuid, usize)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    created: Vec<(usize, PathBuf, Option<Image>)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    uncopied: Vec<PathBuf>,
    #[serde(default)]
    joined: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    undid: Option<(Uuid, usize)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    open: Option<Uuid>,
}
#[derive(Serialize, Deserialize)]
struct Edit {
    path: PathBuf,
    before: Image,
    after: Option<Image>,
}
impl From<Saved> for Point {
    fn from(p: Saved) -> Self {
        let edits = p.files.into_iter().map(|e| Change {
            path: e.path,
            before: Some(e.before),
            after: e.after,
        });
        let mut files = edits.collect::<Vec<_>>();
        for (place, path, image) in p.created {
            let change = Change {
                path,
                before: None,
                after: image,
            };
            files.insert(place.min(files.len()), change);
        }
        Self {
            files,
            label: p.label,
            when: p.when,
            skipped: p.skipped,
            uncopied: p.uncopied,
            joined: p.joined,
            turn: p.turn,
            undid: p.undid,
            open: p.open,
        }
    }
}
impl From<Point> for Saved {
    fn from(p: Point) -> Self {
        let (mut files, mut created) = (Vec::new(), Vec::new());
        for change in p.files {
            let place = files.len() + created.len();
            let Change {
                path,
                before,
                after,
            } = change;
            match before {
                Some(before) => files.push(Edit {
                    path,
                    before,
                    after,
                }),
                None => created.push((place, path, after)),
            }
        }
        Self {
            files,
            created,
            label: p.label,
            when: p.when,
            skipped: p.skipped,
            uncopied: p.uncopied,
            joined: p.joined,
            turn: p.turn,
            undid: p.undid,
            open: p.open,
        }
    }
}
/// Which commands of a turn were captured. Kept while any of its points is.
#[derive(Clone, Serialize, Deserialize)]
struct Coverage {
    turn: (Uuid, usize),
    commands: Vec<usize>,
    /// Some change of the turn has no copy.
    lost: bool,
    /// Every recorded command is still here, with the files it created. Journals
    /// from before new files were covered never say so.
    #[serde(default)]
    whole: bool,
    /// Files that the person returned with Undo.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    undone: Vec<PathBuf>,
    /// The last undo never finished, and files still wait for it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    cut: bool,
}
#[derive(Clone, Serialize, Deserialize)]
struct Journal {
    root: PathBuf,
    points: Vec<Point>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    turns: Vec<Coverage>,
}
pub(crate) struct Capture {
    root: PathBuf,
    file: PathBuf,
    label: String,
    /// Tracked files first, then the untracked ones.
    before: Vec<(PathBuf, Image)>,
    tracked: usize,
    pending: PathBuf,
    skipped: usize,
    /// Tracked files that did not exist.
    missing: Vec<PathBuf>,
    /// Files without a copy, to notice a change.
    others: Vec<(PathBuf, Option<Stamp>)>,
    /// `None` when Git could not list the folder.
    known: Option<Known>,
    /// As it was before the command, which could have changed it.
    private: Private,
    turn: Option<TurnId>,
}
/// What Git lists before a command, in lower case: tracked, untracked and
/// ignored files, and folders it does not look into. A file counts as created
/// only when neither it nor a folder above it is here. Undo deletes created
/// files, so a name that some file systems treat as the same is not a new one.
struct Known(HashSet<String>);
impl Known {
    fn key(name: &str) -> String {
        name.trim_end_matches('/').to_lowercase()
    }
    fn covers(&self, name: &str) -> bool {
        let key = Self::key(name);
        let above = key.match_indices('/').map(|(i, _)| &key[..i]);
        above.chain([key.as_str()]).any(|k| self.0.contains(k))
    }
}
/// Enough to notice a change to a file that Molt does not copy.
#[derive(PartialEq)]
struct Stamp {
    len: u64,
    modified: Option<std::time::SystemTime>,
    #[cfg(unix)]
    changed: (i64, i64),
}
fn stamp(full: &Path) -> Option<Stamp> {
    #[cfg(unix)]
    use std::os::unix::fs::MetadataExt;
    let meta = full.symlink_metadata().ok()?;
    Some(Stamp {
        len: meta.len(),
        modified: meta.modified().ok(),
        #[cfg(unix)]
        changed: (meta.ctime(), meta.ctime_nsec()),
    })
}
/// Untracked and ignored names. A folder that Git does not look into ends in `/`.
fn unlisted(root: &Path) -> Option<(Vec<String>, Vec<String>)> {
    let raw = run(
        root,
        &[
            "status",
            "--porcelain=v1",
            "--no-renames",
            "--untracked-files=all",
            "--ignored=matching",
            "--ignore-submodules=all",
            "-z",
        ],
    )
    .ok()?;
    let (mut untracked, mut ignored) = (Vec::new(), Vec::new());
    for line in raw.split_terminator('\0') {
        match line.split_at_checked(3)? {
            ("?? ", name) => untracked.push(name.to_owned()),
            ("!! ", name) => ignored.push(name.to_owned()),
            _ => (),
        }
    }
    Some((untracked, ignored))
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
                "build" | "target" | "dist" | "node_modules" | "vendor" | "__pycache__" | "env"
            )
            || crate::files::sensitive_name(&part)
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
/// The full path, or `None` when a folder above the file does not exist.
fn checked(root: &Path, path: &Path) -> Result<Option<PathBuf>, String> {
    if !eligible(path) || root.canonicalize().as_deref().ok() != Some(root) {
        return Err("Unsafe checkpoint path.".into());
    }
    let mut dir = root.to_owned();
    for part in path.parent().ok_or(STALE)?.components() {
        dir.push(part);
        let meta = match dir.symlink_metadata() {
            Ok(meta) => meta,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(fail(e)),
        };
        if linked(&meta) || !meta.is_dir() {
            return Err("Linked or replaced parent folder.".into());
        }
    }
    if dir.canonicalize().map_err(fail)? != dir {
        return Err("Project path changed.".into());
    }
    Ok(Some(root.join(path)))
}
/// The file as it is now, or `None` when it does not exist.
fn look(root: &Path, path: &Path) -> Result<Option<Image>, String> {
    checked(root, path)?.map_or(Ok(None), |full| image(&full))
}
/// The same for a copy that Molt keeps, so never a file the person marked private.
fn copy(root: &Path, path: &Path, private: &Private) -> Result<Option<Image>, String> {
    if private.covers(path) {
        return Err("Private.".into());
    }
    look(root, path)
}
fn image(full: &Path) -> Result<Option<Image>, String> {
    let Some((bytes, mode)) = bytes(full)? else {
        return Ok(None);
    };
    let text = String::from_utf8(bytes).map_err(|_| "Not UTF-8 text.")?;
    if text.contains('\0') || crate::files::private_key_marker(&text) {
        return Err("Not UTF-8 text.".into());
    }
    Ok(Some(Image { text, mode }))
}
fn bytes(full: &Path) -> Result<Option<(Vec<u8>, u32)>, String> {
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
    let mut bytes = Vec::new();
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
        .read_to_end(&mut bytes)
        .map_err(fail)?;
    if bytes.len() as u64 > FILE {
        return Err("Not a small regular file.".into());
    }
    Ok(Some((bytes, mode)))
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
                turns: vec![],
            });
        }
        Ok(m) if m.is_file() && !linked(&m) && m.len() <= 32 * 1024 * 1024 => (),
        _ => return Err("Cannot open checkpoint journal safely.".into()),
    }
    let data: Journal = read_json(file)?;
    if data.root != root || data.points.len() > POINTS {
        return Err("Checkpoint journal does not match project.".into());
    }
    Ok(data)
}
/// One reader or writer at a time for each journal. A read can also close an
/// unfinished undo, which must never be one that is still running.
fn lock(file: &Path) -> MutexGuard<'static, ()> {
    // One small lock for each folder that was opened.
    static LOCKS: Mutex<BTreeMap<PathBuf, &'static Mutex<()>>> = Mutex::new(BTreeMap::new());
    let mut locks = LOCKS.lock().unwrap_or_else(PoisonError::into_inner);
    let lock = *locks
        .entry(file.to_owned())
        .or_insert_with(|| Box::leak(Box::default()));
    drop(locks);
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}
/// The journal, after closing the record of an undo that never finished.
fn settled(root: &Path, store: &Path) -> Result<Journal, String> {
    let file = location(root, store)?;
    let _alone = lock(&file);
    let mut data = journal(root, &file)?;
    if undo::settle(root, &mut data) {
        // Without room to save, the next read does this again.
        let _ = data.save(&file);
    }
    Ok(data)
}
pub(super) fn load(root: &Path, store: &Path) -> Result<Vec<Point>, String> {
    Ok(settled(root, store)?.points)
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
    let _alone = lock(&file);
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
        settled(root, store)?;
        let private = Private::load(root)?;
        let pending = file.with_extension("pending.json");
        if pending.try_exists().map_err(fail)? {
            return Err(
                "Inspect and discard the interrupted copy in Changes → Recovery first.".into(),
            );
        }
        let mut before = Vec::new();
        let mut bytes = 0;
        let mut skipped = 0;
        let mut missing = Vec::new();
        let mut others = Vec::new();
        let mut known = HashSet::new();
        let index = run(root, &["ls-files", "--stage", "-z"])?;
        let entries = index.split_terminator('\0').count();
        for (n, line) in index.split_terminator('\0').enumerate() {
            if stop.load(Ordering::Relaxed) {
                return Err("Stopped".into());
            }
            if n >= ENTRIES {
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
            known.insert(Known::key(name));
            let path = PathBuf::from(name);
            let copy = if entry.starts_with("100") {
                copy(root, &path, &private)
            } else {
                Err("Not a regular file.".into())
            };
            match copy {
                Ok(Some(value)) => {
                    bytes += value.text.len();
                    if bytes > CAP {
                        return Err("Eligible text exceeds the 4 MiB checkpoint limit.".into());
                    }
                    before.push((path, value));
                }
                Ok(None) => {
                    skipped += 1;
                    missing.push(path);
                }
                Err(_) => {
                    skipped += 1;
                    // A submodule is a folder. Git compares it, Molt does not.
                    if !entry.starts_with("160") {
                        let now = stamp(&root.join(&path));
                        others.push((path, now));
                    }
                }
            }
        }
        if before.is_empty() {
            return Err(
                "No eligible tracked text files. Disable checkpoints or open a different project."
                    .into(),
            );
        }
        // Untracked files never stop a command. Past a limit they have no copy.
        let tracked = before.len();
        let known = unlisted(root).map(|(untracked, ignored)| {
            known.extend(untracked.iter().chain(&ignored).map(|n| Known::key(n)));
            for (n, name) in untracked.iter().enumerate() {
                if name.ends_with('/') || stop.load(Ordering::Relaxed) {
                    continue;
                }
                let path = PathBuf::from(name);
                if entries + n < ENTRIES
                    && let Ok(Some(value)) = copy(root, &path, &private)
                    && bytes + value.text.len() <= CAP
                {
                    bytes += value.text.len();
                    before.push((path, value));
                } else {
                    let now = stamp(&root.join(&path));
                    others.push((path, now));
                }
            }
            Known(known)
        });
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
            tracked,
            skipped,
            missing,
            others,
            known,
            private,
            turn: None,
        })
    }
    pub(crate) fn for_turn(mut self, turn: Option<TurnId>) -> Self {
        self.turn = turn;
        self
    }
    /// Returns what each turn with a saved checkpoint in this folder changed.
    pub(crate) fn finish(self) -> Result<Vec<Turn>, String> {
        let root = &self.root;
        let created = self.created();
        let mut whole = created.is_some();
        let mut files = Vec::new();
        let mut uncopied = Vec::new();
        let mut skipped = self.skipped;
        let mut bytes = 0;
        for (n, (path, before)) in self.before.into_iter().enumerate() {
            let Ok(after) = look(root, &path) else {
                skipped += 1;
                uncopied.push(path);
                continue;
            };
            if after.as_ref() != Some(&before) {
                let size = after.as_ref().map_or(0, |i| i.text.len());
                if bytes + size > CAP {
                    if n < self.tracked {
                        return Err("Post-command text exceeds the 4 MiB checkpoint limit.".into());
                    }
                    uncopied.push(path);
                    continue;
                }
                bytes += size;
                files.push(Change {
                    path,
                    before: Some(before),
                    after,
                });
            }
        }
        let (created, unclear) = created.unwrap_or_default();
        uncopied.extend(unclear);
        for path in self.missing.into_iter().chain(created) {
            match copy(root, &path, &self.private) {
                Ok(None) => (),
                Ok(Some(after)) if bytes + after.text.len() <= CAP => {
                    bytes += after.text.len();
                    files.push(Change {
                        path,
                        before: None,
                        after: Some(after),
                    });
                }
                _ if root.join(&path).symlink_metadata().is_err() => (),
                _ => uncopied.push(path),
            }
        }
        let touched = |(path, before): (PathBuf, Option<Stamp>)| {
            (stamp(&root.join(&path)) != before).then_some(path)
        };
        uncopied.extend(self.others.into_iter().filter_map(touched));
        let lost = !uncopied.is_empty() || !whole;
        if uncopied.len() > UNCOPIED {
            uncopied.truncate(UNCOPIED);
            whole = false;
        }
        let _alone = lock(&self.file);
        let mut data = journal(root, &self.file)?;
        if let Some(turn) = self.turn {
            data.cover(turn, lost, whole);
        }
        data.points.insert(
            0,
            Point {
                label: self.label,
                when: molt::now(),
                files,
                skipped,
                uncopied,
                joined: 0,
                turn: self.turn.map(|t| (t.chat, t.start)),
                undid: None,
                open: None,
            },
        );
        data.trim();
        data.save(&self.file)?;
        fs::remove_file(self.pending).map_err(fail)?;
        Ok(turns(&data))
    }
    /// Files that Git lists now and did not before the command. The second list
    /// may have existed, for example as an ignored file. `None` if Git cannot say.
    fn created(&self) -> Option<(Vec<PathBuf>, Vec<PathBuf>)> {
        let known = self.known.as_ref()?;
        let raw = run(
            &self.root,
            &[
                "ls-files",
                "--cached",
                "--others",
                "--exclude-standard",
                "-z",
            ],
        )
        .ok()?;
        let compared = (self.before.iter().map(|b| &b.0))
            .chain(&self.missing)
            .chain(self.others.iter().map(|o| &o.0))
            .map(PathBuf::as_path)
            .collect::<HashSet<_>>();
        // A conflict lists a name once for each side.
        let names = raw.split_terminator('\0').collect::<HashSet<_>>();
        let (unclear, created): (Vec<_>, Vec<_>) = names
            .into_iter()
            .filter(|name| !compared.contains(Path::new(name)))
            .partition(|name| known.covers(name));
        // Submodules and nested repositories are not looked into.
        let unclear = unclear.into_iter();
        let unclear = unclear.filter(|name| !self.root.join(name).is_dir());
        let unclear = unclear.collect();
        let paths = |names: Vec<&str>| names.into_iter().map(PathBuf::from).collect();
        Some((paths(created), paths(unclear)))
    }
}
impl Journal {
    fn save(&self, file: &Path) -> Result<(), String> {
        let mut out = tempfile::NamedTempFile::new_in(file.parent().ok_or(STALE)?).map_err(fail)?;
        serde_json::to_writer(&mut out, self).map_err(|e| e.to_string())?;
        if out.as_file().metadata().map_err(fail)?.len() > 32 * 1024 * 1024 {
            return Err("Checkpoint encoding too large.".into());
        }
        out.as_file().sync_all().map_err(fail)?;
        out.persist(file).map_err(|e| fail(e.error))?;
        Ok(())
    }
    fn cover(&mut self, id: TurnId, lost: bool, whole: bool) {
        let turn = (id.chat, id.start);
        // History only grows, so an equal or later command belongs to a turn that
        // was never saved, for example because Molt was killed just after it ran.
        let stale = |c: &Coverage| {
            c.turn.0 == id.chat
                && (c.turn.1 > id.start || c.commands.iter().any(|&n| n >= id.command))
        };
        for old in self.turns.extract_if(.., |c| stale(c)) {
            for point in &mut self.points {
                point.turn.take_if(|t| *t == old.turn);
            }
        }
        if let Some(c) = self.turns.iter_mut().find(|c| c.turn == turn) {
            c.commands.push(id.command);
            c.lost |= lost;
            c.whole &= whole;
        } else {
            self.turns.push(Coverage {
                turn,
                commands: vec![id.command],
                lost,
                whole,
                undone: Vec::new(),
                cut: false,
            });
        }
    }
    /// Commands that changed nothing give way first, so checks after an edit do
    /// not push that edit out. The newest point always stays.
    fn trim(&mut self) {
        while self.points.len() > POINTS {
            match self.points.iter().rposition(Point::idle) {
                Some(i) if i > 0 => drop(self.points.remove(i)),
                _ => self.compact(),
            }
        }
        while self.points.len() > 1 && self.points.iter().map(Point::size).sum::<usize>() > CAP * 2
        {
            self.compact();
        }
        let points = &self.points;
        self.turns
            .retain(|c| points.iter().any(|p| p.turn == Some(c.turn)));
    }
    /// Gives up one point. Two commands of one turn become their net change, so
    /// the turn can still be undone. Only without such a pair is a copy lost.
    fn compact(&mut self) {
        let points = &self.points;
        // The next command of the same turn, if both fit into one point.
        let next = |old: usize| {
            let turn = points[old].turn?;
            let new = points[..old].iter().rposition(|p| p.turn == Some(turn))?;
            (points[old].size() + points[new].size() <= CAP * 2).then_some((old, new))
        };
        let last = points.len() - 1;
        // Keep the newest command by itself while there is another choice.
        let pair = (2..=last).rev().filter_map(next).find(|p| p.1 > 0);
        let pair = pair.or_else(|| next(last));
        let old = self.points.remove(pair.map_or(last, |p| p.0));
        if let Some((_, new)) = pair {
            let new = &mut self.points[new];
            new.files = join(old.files.iter().chain(&new.files));
            new.joined += old.joined + 1;
            new.skipped = new.skipped.max(old.skipped);
            for path in old.uncopied {
                if !new.uncopied.contains(&path) {
                    new.uncopied.push(path);
                }
            }
        } else if !old.idle()
            && let Some(c) = self.turns.iter_mut().find(|c| Some(c.turn) == old.turn)
        {
            c.lost = true;
            c.whole = false;
        }
    }
}

/// Positions in the visible history of one chat.
#[derive(Clone, Copy)]
pub(crate) struct TurnId {
    pub chat: Uuid,
    pub start: usize,
    pub command: usize,
}
/// The net effect of one turn's commands on the files that checkpoints cover.
pub(crate) struct Turn {
    chat: Uuid,
    start: usize,
    pub commands: Vec<usize>,
    pub files: Vec<String>,
    /// How many of the files did not exist before the turn.
    pub created: usize,
    /// How many of the files the person returned with Undo.
    pub undone: usize,
    /// The last undo never finished, for example because Molt was killed.
    pub cut: bool,
    /// Files that changed but have no copy.
    pub uncopied: Vec<String>,
    /// A change is known to be missing.
    pub lost: bool,
    /// The state before the turn is known for every file listed.
    pub whole: bool,
    pub clipped: bool,
    patch: String,
}
impl Turn {
    pub(crate) fn show(&self, ui: &mut eframe::egui::Ui) {
        // Without a Git index line, no hunk of this text can ever be staged.
        super::diff_ui::show(ui, &self.patch, false, true, &mut None);
    }
}
/// The net change to one file.
struct Part<'a> {
    path: &'a Path,
    before: Option<&'a Image>,
    after: Option<&'a Image>,
    /// Something else edited the file between two of the changes.
    split: bool,
}
impl Part<'_> {
    fn change(&self) -> Change {
        Change {
            path: self.path.to_owned(),
            before: self.before.cloned(),
            after: self.after.cloned(),
        }
    }
}
/// Joins each file's consecutive changes, oldest first. If something else edited
/// it between two commands, the parts stay apart. Parts that end as they began
/// are here too: they can be the only sign of such an edit.
fn runs<'a>(changes: impl Iterator<Item = &'a Change>) -> Vec<Part<'a>> {
    let mut parts: Vec<Part> = Vec::new();
    let mut last = HashMap::new();
    for change in changes {
        let path = change.path.as_path();
        let mut split = false;
        if let Some(&i) = last.get(path) {
            let part: &mut Part = &mut parts[i];
            if part.after == change.before.as_ref() {
                part.after = change.after.as_ref();
                continue;
            }
            part.split = true;
            split = true;
        }
        last.insert(path, parts.len());
        parts.push(Part {
            path,
            before: change.before.as_ref(),
            after: change.after.as_ref(),
            split,
        });
    }
    parts.sort_by_key(|p| p.path);
    parts
}
/// What a turn's changes add up to.
fn net<'a>(changes: impl Iterator<Item = &'a Change>) -> Vec<Part<'a>> {
    let mut parts = runs(changes);
    parts.retain(|p| p.before != p.after);
    parts
}
/// The same changes in fewer steps, for one point instead of two. Loses nothing
/// that `net` can see.
fn join<'a>(changes: impl Iterator<Item = &'a Change>) -> Vec<Change> {
    runs(changes).iter().map(Part::change).collect()
}
// Every line of an open diff is laid out in each frame.
const PATCH: usize = 32 * 1024;
const LINES: usize = 600;
/// A bounded diff of several files, and whether it was cut short.
fn diff(parts: &[Part]) -> (String, bool) {
    let mut out = String::new();
    let mut cells = 4_000_000;
    for part in parts {
        let name = part.path.display().to_string();
        let start = out.len();
        patch(&mut out, &name, part.before, part.after, &mut cells);
        let end = out
            .match_indices('\n')
            .nth(LINES - 1)
            .map_or(out.len(), |(i, _)| i + 1);
        let end = out.floor_char_boundary(end.min(PATCH));
        if end < out.len() {
            out.truncate(end);
            // Its line counts are then not those of the whole file.
            if let Some(i) = out[start.min(end)..].find('\n') {
                let title = format!("+++ b/{name} · first part only\n");
                out.insert_str(start + i + 1, &title);
            }
            return (out, true);
        }
    }
    (out, false)
}
impl Journal {
    /// A turn's changes, oldest first.
    fn changes(&self, turn: (Uuid, usize)) -> impl Iterator<Item = &Change> {
        let points = self.points.iter().rev();
        points
            .filter(move |p| p.turn == Some(turn))
            .flat_map(|p| &p.files)
    }
    fn uncopied(&self, turn: (Uuid, usize)) -> std::collections::BTreeSet<&Path> {
        let points = self.points.iter().filter(|p| p.turn == Some(turn));
        points
            .flat_map(|p| p.uncopied.iter().map(PathBuf::as_path))
            .collect()
    }
}
fn turns(data: &Journal) -> Vec<Turn> {
    data.turns
        .iter()
        .map(|c| {
            let parts = net(data.changes(c.turn));
            let (patch, clipped) = diff(&parts);
            let mut files = parts.iter().map(|p| p.path).collect::<Vec<_>>();
            files.dedup();
            Turn {
                chat: c.turn.0,
                start: c.turn.1,
                commands: c.commands.clone(),
                created: parts.iter().filter(|p| p.before.is_none()).count(),
                undone: files
                    .iter()
                    .filter(|f| c.undone.iter().any(|u| u == *f))
                    .count(),
                cut: c.cut,
                files: files.iter().map(|f| f.display().to_string()).collect(),
                uncopied: data.uncopied(c.turn).into_iter().map(plain).collect(),
                lost: c.lost,
                whole: c.whole,
                clipped,
                patch,
            }
        })
        .collect()
}
/// A name that has no copy was never checked. Show control characters as text.
fn plain(path: &Path) -> String {
    let name = path.display().to_string();
    if name.contains(char::is_control) {
        name.escape_debug().to_string()
    } else {
        name
    }
}
/// A unified diff for reading only. `cells` bounds the work over a whole turn;
/// past it, the differing middle of a file is shown as one replaced block.
fn patch(
    out: &mut String,
    name: &str,
    before: Option<&Image>,
    after: Option<&Image>,
    cells: &mut usize,
) {
    use std::fmt::Write;
    let text = |i: Option<&Image>| i.map_or("", |i| i.text.as_str()).to_owned();
    let (old, new) = (text(before), text(after));
    let a = old.lines().collect::<Vec<_>>();
    let b = new.lines().collect::<Vec<_>>();
    let _ = writeln!(out, "diff a/{name} b/{name}");
    if a == b {
        out.push_str(match (before, after) {
            (_, None) => "Deleted an empty file.\n",
            (None, _) => "Created an empty file.\n",
            _ if old == new => "Only permissions changed.\n",
            _ => "Only line endings changed.\n",
        });
        return;
    }
    let _ = match (before, after) {
        (_, None) => writeln!(out, "deleted\n--- a/{name}\n+++ /dev/null"),
        (None, _) => writeln!(out, "new\n--- /dev/null\n+++ b/{name}"),
        _ => writeln!(out, "--- a/{name}\n+++ b/{name}"),
    };
    let same = |(x, y): &(&&str, &&str)| x == y;
    let head = a.iter().zip(&b).take_while(same).count();
    let (x, y) = (&a[head..], &b[head..]);
    let tail = x.iter().rev().zip(y.iter().rev()).take_while(same).count();
    let (x, y) = (&x[..x.len() - tail], &y[..y.len() - tail]);
    let mut rows = a[..head].iter().map(|l| (' ', *l)).collect::<Vec<_>>();
    let (mut i, mut j) = (0, 0);
    let size = (x.len() + 1) * (y.len() + 1);
    if size <= *cells {
        *cells -= size;
        // Longest common subsequence, filled from the end.
        let w = y.len() + 1;
        let mut best = vec![0_u16; size];
        for i in (0..x.len()).rev() {
            for j in (0..y.len()).rev() {
                best[i * w + j] = if x[i] == y[j] {
                    best[(i + 1) * w + j + 1] + 1
                } else {
                    best[(i + 1) * w + j].max(best[i * w + j + 1])
                };
            }
        }
        while i < x.len() && j < y.len() {
            if x[i] == y[j] {
                rows.push((' ', x[i]));
                (i, j) = (i + 1, j + 1);
            } else if best[(i + 1) * w + j] >= best[i * w + j + 1] {
                rows.push(('-', x[i]));
                i += 1;
            } else {
                rows.push(('+', y[j]));
                j += 1;
            }
        }
    }
    rows.extend(x[i..].iter().map(|l| ('-', *l)));
    rows.extend(y[j..].iter().map(|l| ('+', *l)));
    rows.extend(a[a.len() - tail..].iter().map(|l| (' ', *l)));
    // Three lines of context around each change, as Git shows it.
    let mut near = vec![false; rows.len()];
    for (n, _) in rows.iter().enumerate().filter(|(_, r)| r.0 != ' ') {
        near[n.saturating_sub(3)..(n + 4).min(rows.len())].fill(true);
    }
    let (mut old, mut new, mut at) = (1, 1, 0);
    for group in near.chunk_by(|p, q| p == q) {
        let part = &rows[at..at + group.len()];
        at += group.len();
        let olds = part.iter().filter(|r| r.0 != '+').count();
        let news = part.iter().filter(|r| r.0 != '-').count();
        if group[0] {
            let from = |line: usize, count: usize| if count == 0 { line - 1 } else { line };
            let _ = writeln!(
                out,
                "@@ -{},{olds} +{},{news} @@",
                from(old, olds),
                from(new, news)
            );
            for (sign, line) in part {
                let _ = writeln!(out, "{sign}{line}");
            }
        }
        old += olds;
        new += news;
    }
}

/// The active folder's turns. Workers send theirs before their result, so a
/// line is ready when its turn ends and does not arrive late and move the chat.
pub(crate) struct Turns {
    root: PathBuf,
    list: Vec<Turn>,
    load: bool,
    // Drops a read that began before a newer checkpoint was written.
    edition: usize,
    tx: mpsc::Sender<(PathBuf, Option<usize>, Vec<Turn>)>,
    rx: mpsc::Receiver<(PathBuf, Option<usize>, Vec<Turn>)>,
}
impl Default for Turns {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            root: PathBuf::new(),
            list: Vec::new(),
            load: false,
            edition: 0,
            tx,
            rx,
        }
    }
}
impl Turns {
    pub(crate) fn publisher(&self, root: PathBuf) -> impl FnOnce(Vec<Turn>) + Send + use<> {
        let tx = self.tx.clone();
        move |list| {
            let _ = tx.send((root, None, list));
        }
    }
    /// Read the journal again, for example after it was cleared.
    pub(crate) fn reload(&mut self) {
        self.load = true;
    }
    pub(crate) fn poll(&mut self, ctx: &eframe::egui::Context, root: &Path, store: Option<&Path>) {
        if self.root != root {
            self.root = root.to_owned();
            self.list.clear();
            self.edition += 1;
            self.load = true;
        }
        for (root, edition, list) in self.rx.try_iter() {
            if root == self.root && edition.is_none_or(|e| e == self.edition) {
                self.edition += 1;
                self.list = list;
                // The chat follows its end one frame after it grows.
                ctx.request_repaint();
            }
        }
        if std::mem::take(&mut self.load)
            && !root.as_os_str().is_empty()
            && let Some(store) = store
        {
            self.edition += 1;
            let (tx, edition, ctx) = (self.tx.clone(), self.edition, ctx.clone());
            let (root, store) = (root.to_owned(), store.to_owned());
            std::thread::spawn(move || {
                // Recovery reports a journal that cannot be read. Here there is
                // then no checkpoint to show.
                let list = settled(&root, &store)
                    .map(|data| turns(&data))
                    .unwrap_or_default();
                let _ = tx.send((root, Some(edition), list));
                ctx.request_repaint();
            });
        }
    }
    #[cfg(test)]
    pub(crate) fn fixture(chat: Uuid, start: usize, commands: &[usize]) -> Self {
        Self {
            root: std::env::temp_dir(),
            list: vec![Turn {
                chat,
                start,
                commands: commands.to_vec(),
                files: vec![],
                created: 0,
                undone: 0,
                cut: false,
                uncopied: vec![],
                lost: false,
                whole: true,
                clipped: false,
                patch: String::new(),
            }],
            ..Self::default()
        }
    }
    /// Gives the turns of a fixture one changed file, and perhaps an undo that
    /// never finished.
    #[cfg(test)]
    pub(crate) fn with_file(mut self, name: &str, text: &str, cut: bool) -> Self {
        let change = Change {
            path: name.into(),
            before: None,
            after: Some(Image {
                text: text.into(),
                mode: 0o644,
            }),
        };
        for turn in &mut self.list {
            turn.files = vec![name.into()];
            turn.cut = cut;
            (turn.patch, turn.clipped) = diff(&net([&change].into_iter()));
        }
        self
    }
    pub(crate) fn get(&self, chat: Uuid, start: usize) -> Option<&Turn> {
        self.list
            .iter()
            .find(|t| t.chat == chat && t.start == start)
    }
}
impl Change {
    pub(super) fn preview(&self) -> String {
        let text = |i: &Option<Image>| i.as_ref().map_or(String::new(), |i| i.text.clone());
        let (old, new) = (text(&self.before), text(&self.after));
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
            if self.before.is_none() {
                "no file".into()
            } else {
                old.len().to_string()
            },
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
    pub(super) fn created(&self) -> bool {
        self.before.is_none()
    }
    pub(super) fn restore(&self, root: &Path, store: &Path) -> Result<(), String> {
        repository(root)?;
        let file = location(root, store)?;
        let _alone = lock(&file);
        let mut data = journal(root, &file)?;
        let point = data.points.iter().find(|p| p.files.contains(self));
        let undid = point.ok_or("Checkpoint expired; refresh.")?.undid;
        let back = Change {
            path: self.path.clone(),
            before: self.after.clone(),
            after: self.before.clone(),
        };
        let tmp = back.prepare(root, None)?;
        back.write(root, tmp)?;
        // Taking a file back out of an undo means that it is no longer undone.
        if let Some(c) = data.turns.iter_mut().find(|c| Some(c.turn) == undid) {
            c.undone.retain(|p| *p != self.path);
            data.save(&file)?;
        }
        Ok(())
    }
    /// Checks that the file is still `before` and writes `after` beside its
    /// place, under a random name unless one is given. No project file changes yet.
    fn prepare(
        &self,
        root: &Path,
        name: Option<&str>,
    ) -> Result<Option<tempfile::NamedTempFile>, String> {
        if look(root, &self.path)? != self.before {
            return Err(STALE.into());
        }
        let Some(image) = &self.after else {
            return Ok(None);
        };
        // The nearest folder that exists, so the last step is only a rename.
        let mut dir = root.join(&self.path);
        while dir.pop() && !dir.exists() {}
        let tmp = match name {
            // Never opens a file that already has this name.
            Some(name) => tempfile::Builder::new()
                .prefix(name)
                .rand_bytes(0)
                .tempfile_in(dir),
            None => tempfile::NamedTempFile::new_in(dir),
        };
        let mut tmp = tmp.map_err(fail)?;
        tmp.write_all(image.text.as_bytes()).map_err(fail)?;
        #[cfg(unix)]
        let permissions = {
            use std::os::unix::fs::PermissionsExt;
            fs::Permissions::from_mode(image.mode & 0o777)
        };
        #[cfg(not(unix))]
        let permissions = {
            let mut permissions = tmp.as_file().metadata().map_err(fail)?.permissions();
            permissions.set_readonly(image.mode != 0);
            permissions
        };
        tmp.as_file().set_permissions(permissions).map_err(fail)?;
        tmp.as_file().sync_all().map_err(fail)?;
        Ok(Some(tmp))
    }
    /// Checks once more and then replaces, creates or deletes the file.
    fn write(&self, root: &Path, tmp: Option<tempfile::NamedTempFile>) -> Result<(), String> {
        if look(root, &self.path)? != self.before {
            return Err(STALE.into());
        }
        let full = root.join(&self.path);
        let Some(tmp) = tmp else {
            return fs::remove_file(full).map_err(fail);
        };
        if self.before.is_some() {
            tmp.persist(full).map_err(|e| fail(e.error))?;
        } else {
            fs::create_dir_all(full.parent().ok_or(STALE)?).map_err(fail)?;
            // The folders are new, so make sure that none of them is a link.
            checked(root, &self.path)?.ok_or(STALE)?;
            tmp.persist_noclobber(full).map_err(|e| fail(e.error))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) struct Fixture {
        _temp: tempfile::TempDir,
        pub root: PathBuf,
        pub vault: PathBuf,
        pub chat: Uuid,
    }
    impl Fixture {
        pub fn new(files: &[&str]) -> Self {
            let temp = tempfile::tempdir().unwrap();
            let base = temp.path().canonicalize().unwrap();
            let (root, vault) = (base.join("project"), base.join("vault"));
            fs::create_dir(&root).unwrap();
            fs::create_dir(&vault).unwrap();
            run(&root, &["init"]).unwrap();
            run(&root, &["config", "--local", "core.autocrlf", "false"]).unwrap();
            for name in files {
                fs::write(root.join(name), "one\n").unwrap();
                run(&root, &["add", "--", name]).unwrap();
            }
            Self {
                _temp: temp,
                root,
                vault,
                chat: Uuid::new_v4(),
            }
        }
        pub fn command(&self, start: usize, command: usize, work: impl FnOnce(&Path)) -> Vec<Turn> {
            let id = TurnId {
                chat: self.chat,
                start,
                command,
            };
            let stop = AtomicBool::new(false);
            let capture = Capture::begin(&self.root, &self.vault, "Test".into(), &stop)
                .unwrap()
                .for_turn(Some(id));
            work(&self.root);
            capture.finish().unwrap()
        }
        pub fn write(&self, start: usize, command: usize, text: &str) -> Vec<Turn> {
            self.command(start, command, |root| {
                fs::write(root.join("a.txt"), text).unwrap();
            })
        }
    }
    fn image_of(text: &str) -> Image {
        Image {
            text: text.into(),
            mode: 0o644,
        }
    }

    /// Joining and saving points must not change what a turn's changes add up to,
    /// for every order of up to four commands and edits by others in between.
    #[test]
    fn joined_and_saved_points_add_up_to_the_same_changes() {
        let states = [None, Some("a"), Some("b"), Some("c")].map(|text| {
            text.map(|text: &str| Image {
                text: text.into(),
                mode: 0o644,
            })
        });
        // A command that leaves the file as it was is not recorded.
        let all = (0..16).map(|n| (n / 4, n % 4)).filter(|(a, b)| a != b);
        let all = all.map(|(a, b)| Change {
            path: "a.txt".into(),
            before: states[a].clone(),
            after: states[b].clone(),
        });
        let all = all.collect::<Vec<_>>();
        let saved = |files: Vec<Change>| {
            let point = Point {
                label: String::new(),
                when: 0,
                files,
                skipped: 0,
                uncopied: Vec::new(),
                joined: 0,
                turn: None,
                undid: None,
                open: None,
            };
            let json = serde_json::to_string(&point).unwrap();
            serde_json::from_str::<Point>(&json).unwrap().files
        };
        let sum = |files: &[Change]| {
            let parts = net(files.iter()).into_iter();
            parts.map(|p| (p.change(), p.split)).collect::<Vec<_>>()
        };
        for n in 0..all.len().pow(4) {
            let commands = [1, 12, 144, 1728].map(|unit| all[n / unit % 12].clone());
            let mut point = vec![commands[0].clone()];
            for (i, next) in commands.iter().enumerate().skip(1) {
                point = saved(join(point.iter().chain([next])));
                assert_eq!(sum(&point), sum(&commands[..=i]), "{commands:?}");
            }
        }
    }

    #[test]
    fn a_turn_shows_the_net_change_of_its_commands_only() {
        let f = Fixture::new(&["a.txt", "b.txt"]);
        f.write(0, 1, "two\n");
        let turns = f.write(0, 3, "three\n");
        assert_eq!(turns.len(), 1);
        assert_eq!(turns[0].files, ["a.txt"]);
        assert!(turns[0].patch.contains("-one\n+three\n") && !turns[0].patch.contains("two"));
        assert!(!turns[0].lost);
        // Going back to the start is no change.
        let turns = f.write(0, 5, "one\n");
        assert!(turns[0].files.is_empty() && turns[0].patch.is_empty());
        // An edit between two commands is not the turn's own.
        f.write(8, 9, "two\n");
        fs::write(f.root.join("a.txt"), "PERSON\n").unwrap();
        let turns = f.write(8, 11, "PERSON\nlast\n");
        assert_eq!(turns.len(), 2);
        assert_eq!(turns[1].files, ["a.txt"]);
        assert!(turns[1].patch.contains("-one\n+two\n"));
        assert!(turns[1].patch.contains(" PERSON\n+last\n"));
        // Another chat in the folder has its own turns, and an untagged capture none.
        let other = Fixture {
            chat: Uuid::new_v4(),
            _temp: tempfile::tempdir().unwrap(),
            root: f.root.clone(),
            vault: f.vault.clone(),
        };
        let turns = other.write(8, 9, "other\n");
        assert_eq!(turns.len(), 3);
        assert_eq!(turns[2].chat, other.chat);
        let stop = AtomicBool::new(false);
        let capture = Capture::begin(&f.root, &f.vault, "Test".into(), &stop).unwrap();
        fs::write(f.root.join("b.txt"), "nobody\n").unwrap();
        let turns = capture.finish().unwrap();
        assert!(turns.iter().all(|t| !t.patch.contains("nobody")));
    }

    #[test]
    fn checks_after_an_edit_do_not_push_it_out_and_a_lost_edit_is_reported() {
        let f = Fixture::new(&["a.txt"]);
        f.write(0, 1, "two\n");
        for n in 0..20 {
            let turns = f.command(0, 3 + n * 2, |_| ());
            assert_eq!(turns[0].files, ["a.txt"]);
            assert!(!turns[0].lost);
        }
        assert_eq!(load(&f.root, &f.vault).unwrap().len(), POINTS);
        // Past the limit, a long turn keeps its net change instead of losing its start.
        for n in 0..POINTS * 2 {
            let turns = f.write(0, 50 + n * 2, &format!("edit {n}\n"));
            assert!(turns[0].whole && !turns[0].lost, "{n}");
            assert!(turns[0].patch.contains(&format!("-one\n+edit {n}\n")));
        }
        let points = load(&f.root, &f.vault).unwrap();
        assert_eq!(points.len(), POINTS);
        let commands = points.iter().map(|p| p.joined + 1).sum::<usize>();
        assert!(points[0].joined == 0 && commands == POINTS * 2 + 1);
        // Turns of one command cannot be joined, so the oldest goes as a whole.
        for n in 0..POINTS {
            let turns = f.write(100 + n * 2, 101 + n * 2, &format!("later {n}\n"));
            assert_eq!(turns[0].start == 0, n < POINTS - 1, "{n}");
            assert!(turns.iter().all(|t| t.whole && !t.lost));
        }
        // Too much text for one point: the older copy goes, and the turn says so.
        let f = Fixture::new(&["a.txt"]);
        for i in 0..40 {
            fs::write(f.root.join(format!("{i}.txt")), "x".repeat(100_000)).unwrap();
        }
        let fill = |n: usize, text: &str| {
            f.command(0, n, |root| {
                for i in 0..40 {
                    fs::write(root.join(format!("{i}.txt")), text.repeat(100_000)).unwrap();
                }
            })
        };
        assert!(fill(1, "y")[0].whole);
        // Something else changes every file, so the parts cannot become one.
        for i in 0..40 {
            fs::write(f.root.join(format!("{i}.txt")), "p".repeat(100_000)).unwrap();
        }
        let turns = fill(3, "z");
        assert!(turns[0].lost && !turns[0].whole);
        assert_eq!(load(&f.root, &f.vault).unwrap().len(), 1);
    }

    #[test]
    fn changes_that_cannot_be_compared_mark_the_turn_incomplete() {
        let f = Fixture::new(&["a.txt", "b.txt"]);
        let turns = f.command(0, 1, |root| fs::remove_file(root.join("a.txt")).unwrap());
        assert!(turns[0].patch.contains("+++ /dev/null") && !turns[0].lost);
        // Written again by the next command, so it was edited, not deleted.
        let turns = f.write(0, 3, "back\n");
        assert!(turns[0].patch.contains("-one\n+back\n") && !turns[0].lost);
        let turns = f.command(6, 7, |root| {
            fs::write(root.join("b.txt"), vec![b'x'; FILE as usize + 1]).unwrap();
        });
        assert!(turns[1].lost && turns[1].files.is_empty());
        assert_eq!(turns[1].uncopied, ["b.txt"]);
    }

    #[test]
    fn copies_from_messages_that_were_never_saved_do_not_join_a_new_turn() {
        let f = Fixture::new(&["a.txt"]);
        f.write(0, 1, "kept\n");
        f.write(4, 5, "lost a\n");
        f.write(4, 7, "lost b\n");
        // Killed before saving: the next message takes position 4 again.
        let turns = f.write(4, 5, "new\n");
        assert_eq!(turns.len(), 2);
        assert_eq!(turns[1].commands, [5]);
        assert!(turns[1].patch.contains("-lost b\n+new\n"));
        assert!(!turns[1].patch.contains("lost a"));
        // Recovery still has every copy.
        assert_eq!(load(&f.root, &f.vault).unwrap().len(), 4);
    }

    #[test]
    fn journals_without_turns_stay_readable() {
        let f = Fixture::new(&["a.txt"]);
        f.write(0, 1, "two\n");
        let file = location(&f.root, &f.vault).unwrap();
        let mut old: serde_json::Value = read_json(&file).unwrap();
        old.as_object_mut().unwrap().remove("turns").unwrap();
        let point = old["points"][0].as_object_mut().unwrap();
        point.remove("turn").unwrap();
        fs::write(&file, old.to_string()).unwrap();
        assert_eq!(load(&f.root, &f.vault).unwrap().len(), 1);
        let turns = f.write(4, 5, "three\n");
        assert!(turns.len() == 1 && turns[0].patch.contains("-two\n+three\n"));
        assert!(!turns[0].lost);
    }

    #[test]
    fn diffs_apply_exactly_and_stay_bounded() {
        let f = Fixture::new(&["a.txt"]);
        // A small fixed generator, so a failure repeats.
        let mut seed = 7_u32;
        let mut next = |n: u32| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (seed >> 16) % n
        };
        for case in 0..24 {
            let old = (0..next(60)).map(|_| format!("é{}", next(9)));
            let old = old.collect::<Vec<_>>();
            let mut new = old.clone();
            for _ in 0..=next(5) {
                let at = next(new.len() as u32 + 1) as usize;
                if next(2) == 0 && at < new.len() {
                    new.remove(at);
                } else {
                    new.insert(at, format!("new{}", next(4)));
                }
            }
            let text = |v: &[String]| v.iter().map(|l| format!("{l}\n")).collect::<String>();
            let (old, new) = (text(&old), text(&new));
            if old == new {
                continue;
            }
            // The coarse form, without the line matching, must be right as well.
            let mut cells = if case % 2 == 0 { 4_000_000 } else { 0 };
            let mut out = String::new();
            let after = image_of(&new);
            let before = image_of(&old);
            patch(&mut out, "a.txt", Some(&before), Some(&after), &mut cells);
            fs::write(f.root.join("a.txt"), &old).unwrap();
            super::super::invoke(
                &f.root,
                &["apply".into(), "--unidiff-zero".into(), "-".into()],
                Some(out.clone().into_bytes()),
            )
            .unwrap_or_else(|e| panic!("{e}\n{out}"));
            assert_eq!(fs::read_to_string(f.root.join("a.txt")).unwrap(), new);
        }

        fs::write(f.root.join("a.txt"), "one\n").unwrap();
        let turns = f.write(0, 1, &"é".repeat(30_000));
        assert!(turns[0].clipped && turns[0].patch.len() < PATCH + 100);
        fs::write(f.root.join("a.txt"), "one\n").unwrap();
        let turns = f.write(4, 5, &"line\n".repeat(LINES * 2));
        assert!(turns[1].clipped && turns[1].patch.lines().count() == LINES + 1);
        assert!(turns[1].patch.contains("+++ b/a.txt · first part only\n"));
        let mut out = String::new();
        let (a, b) = (image_of("x\ny\n"), image_of("x\r\ny\r\n"));
        patch(&mut out, "a.txt", Some(&a), Some(&b), &mut 0);
        assert!(out.ends_with("Only line endings changed.\n"));
    }
}
