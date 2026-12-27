//! Desktop-only, opt-in, bounded local recovery. No data enters model history.
use super::{repository, run};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Read, Write},
    path::{Component, Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
};
use uuid::Uuid;

const FILE: u64 = 128 * 1024;
const CAP: usize = 4 * 1024 * 1024;
const POINTS: usize = 8;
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
    /// The chat and the position of the message that started the turn. Never its text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    turn: Option<(Uuid, usize)>,
}
/// Which commands of a turn were captured. Kept while any of its points is.
#[derive(Serialize, Deserialize)]
struct Coverage {
    turn: (Uuid, usize),
    commands: Vec<usize>,
    lost: bool,
}
#[derive(Serialize, Deserialize)]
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
    before: Vec<(PathBuf, Image)>,
    pending: PathBuf,
    skipped: usize,
    missing: Vec<PathBuf>,
    turn: Option<TurnId>,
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
    if text.len() as u64 > FILE || text.contains('\0') || crate::files::private_key_marker(&text) {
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
        let private = crate::files::Private::load(root)?;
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
            if !entry.starts_with("100") || !eligible(&path) || private.covers(&path) {
                skipped += 1;
                continue;
            }
            let value = match checked(root, &path).and_then(|full| image(&full)) {
                Ok(Some(value)) => value,
                other => {
                    skipped += 1;
                    if other.is_ok() {
                        missing.push(path);
                    }
                    continue;
                }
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
            missing,
            turn: None,
        })
    }
    pub(crate) fn for_turn(mut self, turn: Option<TurnId>) -> Self {
        self.turn = turn;
        self
    }
    /// Returns what each turn with a saved checkpoint in this folder changed.
    pub(crate) fn finish(self) -> Result<Vec<Turn>, String> {
        let mut files = Vec::new();
        let mut skipped = self.skipped;
        let mut bytes = 0;
        // A deleted file that this command wrote again has no copy to compare with.
        let mut lost = self.missing.iter().any(|path| {
            checked(&self.root, path).is_ok_and(|full| full.symlink_metadata().is_ok())
        });
        for (path, before) in self.before {
            let Ok(after) = checked(&self.root, &path).and_then(|full| image(&full)) else {
                skipped += 1;
                lost = true;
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
        if let Some(turn) = self.turn {
            data.cover(turn, lost);
        }
        data.points.insert(
            0,
            Point {
                label: self.label,
                when: molt::now(),
                files,
                skipped,
                turn: self.turn.map(|t| (t.chat, t.start)),
            },
        );
        data.trim();
        let mut out =
            tempfile::NamedTempFile::new_in(self.file.parent().ok_or(STALE)?).map_err(fail)?;
        serde_json::to_writer(&mut out, &data).map_err(|e| e.to_string())?;
        if out.as_file().metadata().map_err(fail)?.len() > 32 * 1024 * 1024 {
            return Err("Checkpoint encoding too large.".into());
        }
        out.as_file().sync_all().map_err(fail)?;
        out.persist(self.file).map_err(|e| fail(e.error))?;
        fs::remove_file(self.pending).map_err(fail)?;
        Ok(turns(&data))
    }
}
impl Journal {
    fn cover(&mut self, id: TurnId, lost: bool) {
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
        } else {
            self.turns.push(Coverage {
                turn,
                commands: vec![id.command],
                lost,
            });
        }
    }
    /// Commands that changed nothing give way first, so checks after an edit do
    /// not push that edit out. The newest point always stays.
    fn trim(&mut self) {
        let size = |p: &Point| {
            p.files
                .iter()
                .map(|c| c.before.text.len() + c.after.as_ref().map_or(0, |i| i.text.len()))
                .sum::<usize>()
        };
        while self.points.len() > POINTS {
            let empty = self.points.iter().rposition(|p| p.files.is_empty());
            self.evict(empty.filter(|&i| i > 0).unwrap_or(POINTS));
        }
        while self.points.iter().map(size).sum::<usize>() > CAP * 2 {
            self.evict(self.points.len() - 1);
        }
        let points = &self.points;
        self.turns
            .retain(|c| points.iter().any(|p| p.turn == Some(c.turn)));
    }
    fn evict(&mut self, at: usize) {
        let old = self.points.remove(at);
        if !old.files.is_empty()
            && let Some(c) = self.turns.iter_mut().find(|c| Some(c.turn) == old.turn)
        {
            c.lost = true;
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
    /// A change is known to be missing.
    pub lost: bool,
    pub clipped: bool,
    patch: String,
}
impl Turn {
    pub(crate) fn show(&self, ui: &mut eframe::egui::Ui) {
        // Without a Git index line, no hunk of this text can ever be staged.
        super::diff_ui::show(ui, &self.patch, false, true, &mut None);
    }
}
// Every line of an open diff is laid out in each frame.
const PATCH: usize = 32 * 1024;
const LINES: usize = 600;
fn turns(data: &Journal) -> Vec<Turn> {
    data.turns
        .iter()
        .map(|c| {
            // Join a file's consecutive changes. If something else edited it
            // between two commands, keep the parts apart.
            let mut parts: Vec<(&Path, &Image, Option<&Image>)> = Vec::new();
            let points = data.points.iter().rev();
            for change in points
                .filter(|p| p.turn == Some(c.turn))
                .flat_map(|p| &p.files)
            {
                match parts.iter_mut().rfind(|p| p.0 == change.path) {
                    Some(part) if part.2 == Some(&change.before) => part.2 = change.after.as_ref(),
                    _ => parts.push((&change.path, &change.before, change.after.as_ref())),
                }
            }
            parts.retain(|(_, before, after)| Some(*before) != *after);
            parts.sort_by_key(|p| p.0);
            let mut turn = Turn {
                chat: c.turn.0,
                start: c.turn.1,
                commands: c.commands.clone(),
                files: Vec::new(),
                lost: c.lost,
                clipped: false,
                patch: String::new(),
            };
            let mut cells = 4_000_000;
            for (path, before, after) in parts {
                let name = path.display().to_string();
                if !turn.clipped {
                    let start = turn.patch.len();
                    patch(&mut turn.patch, &name, before, after, &mut cells);
                    let mut lines = turn.patch.match_indices('\n');
                    let end = lines
                        .nth(LINES - 1)
                        .map_or(turn.patch.len(), |(i, _)| i + 1);
                    let end = turn.patch.floor_char_boundary(end.min(PATCH));
                    if end < turn.patch.len() {
                        turn.clipped = true;
                        turn.patch.truncate(end);
                        // Its line counts are then not those of the whole file.
                        if let Some(i) = turn.patch[start..].find('\n') {
                            let title = format!("+++ b/{name} · first part only\n");
                            turn.patch.insert_str(start + i + 1, &title);
                        }
                    }
                }
                if turn.files.last() != Some(&name) {
                    turn.files.push(name);
                }
            }
            turn
        })
        .collect()
}
/// A unified diff for reading only. `cells` bounds the work over a whole turn;
/// past it, the differing middle of a file is shown as one replaced block.
fn patch(out: &mut String, name: &str, before: &Image, after: Option<&Image>, cells: &mut usize) {
    use std::fmt::Write;
    let new = after.map_or("", |i| i.text.as_str());
    let a = before.text.lines().collect::<Vec<_>>();
    let b = new.lines().collect::<Vec<_>>();
    let _ = writeln!(out, "diff a/{name} b/{name}");
    if a == b {
        out.push_str(match after {
            None => "Deleted an empty file.\n",
            Some(i) if i.text == before.text => "Only permissions changed.\n",
            Some(_) => "Only line endings changed.\n",
        });
        return;
    }
    let _ = match after {
        None => writeln!(out, "deleted\n--- a/{name}\n+++ /dev/null"),
        Some(_) => writeln!(out, "--- a/{name}\n+++ b/{name}"),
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
                let list = location(&root, &store)
                    .and_then(|file| journal(&root, &file))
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
                lost: false,
                clipped: false,
                patch: String::new(),
            }],
            ..Self::default()
        }
    }
    pub(crate) fn get(&self, chat: Uuid, start: usize) -> Option<&Turn> {
        self.list
            .iter()
            .find(|t| t.chat == chat && t.start == start)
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

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixture {
        _temp: tempfile::TempDir,
        root: PathBuf,
        vault: PathBuf,
        chat: Uuid,
    }
    impl Fixture {
        fn new(files: &[&str]) -> Self {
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
        fn command(&self, start: usize, command: usize, work: impl FnOnce(&Path)) -> Vec<Turn> {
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
        fn write(&self, start: usize, command: usize, text: &str) -> Vec<Turn> {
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
        for n in 0..POINTS {
            let turns = f.write(0, 50 + n * 2, &format!("edit {n}\n"));
            assert_eq!(turns[0].lost, n == POINTS - 1, "{n}");
        }
        // A turn without any copy left has nothing to show.
        for n in 0..POINTS {
            f.write(100, 101 + n * 2, &format!("later {n}\n"));
        }
        let turns = f.command(100, 151, |_| ());
        assert!(turns.len() == 1 && turns[0].start == 100 && turns[0].lost);
    }

    #[test]
    fn changes_that_cannot_be_compared_mark_the_turn_incomplete() {
        let f = Fixture::new(&["a.txt", "b.txt"]);
        let turns = f.command(0, 1, |root| fs::remove_file(root.join("a.txt")).unwrap());
        assert!(turns[0].patch.contains("+++ /dev/null") && !turns[0].lost);
        // Written again by the next command, so "deleted" alone would be wrong.
        assert!(f.write(0, 3, "back\n")[0].lost);
        let turns = f.command(6, 7, |root| {
            fs::write(root.join("b.txt"), vec![b'x'; FILE as usize + 1]).unwrap();
        });
        assert!(turns[1].lost && turns[1].files.is_empty());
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
            patch(&mut out, "a.txt", &image_of(&old), Some(&after), &mut cells);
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
        patch(&mut out, "a.txt", &a, Some(&b), &mut 0);
        assert!(out.ends_with("Only line endings changed.\n"));
    }
}
