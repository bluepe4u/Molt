//! Atomic desktop snapshots. A live worker, review or grant is never restorable.
use crate::{Chat, ChatId, Preferences};
use eframe::egui::Context;
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{self, Write},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    thread,
};

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    pub chats: Vec<Chat>,
    pub active: usize,
    pub prefs: Preferences,
}

const SCHEMA: u32 = 1;
const BACKUP: &str = "sessions.pre-schema-1.json";

// Nest the data: a 0.2 reader must fail rather than silently erase working prefixes.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Versioned<T> {
    schema: u32,
    data: T,
}

#[cfg(not(test))]
fn staging_file(root: &Path) -> io::Result<tempfile::NamedTempFile> {
    tempfile::NamedTempFile::new_in(root)
}
#[cfg(test)]
use tests::staging_file;

fn backup(root: &Path, bytes: &[u8]) -> io::Result<()> {
    let path = root.join(BACKUP);
    let mut tmp = staging_file(root)?;
    tmp.write_all(bytes)?;
    tmp.as_file().sync_all()?;
    match tmp.persist_noclobber(&path) {
        Ok(_) => Ok(()),
        Err(e) if e.error.kind() == io::ErrorKind::AlreadyExists && fs::read(&path)? == bytes => {
            Ok(())
        }
        Err(e) => Err(e.error),
    }
}

const MANUAL: &str = "sessions.manual.json";

pub enum Task {
    #[cfg(test)]
    Pause(mpsc::Sender<()>, mpsc::Receiver<()>),
    Save(Snapshot),
    Flush(Arc<Snapshot>, mpsc::Sender<io::Result<()>>),
    Backup(Snapshot),
    Export(Box<Chat>),
    Messages(Box<Chat>),
    Recover,
    Forget,
}
pub enum Update {
    SaveFailed(String),
    Recovered,
    Finished(Result<(String, Vec<Chat>), String>),
}

fn export(
    root: &Path,
    suffix: &str,
    write: impl FnOnce(&mut dyn Write) -> io::Result<()>,
) -> io::Result<String> {
    let mut file = tempfile::Builder::new()
        .prefix("conversation-")
        .suffix(suffix)
        .tempfile_in(root)?;
    {
        let mut writer = io::BufWriter::new(&mut file);
        write(&mut writer)?;
        writer.flush()?;
    }
    file.as_file().sync_all()?;
    let (_, path) = file.keep()?;
    Ok(format!("Exported to {}", path.display()))
}

fn manage(root: &Path, task: Task) -> Result<(String, Vec<Chat>), String> {
    let path = root.join(MANUAL);
    let message = match task {
        #[cfg(test)]
        Task::Pause(started, resume) => {
            started.send(()).unwrap();
            resume
                .recv_timeout(std::time::Duration::from_secs(10))
                .unwrap();
            "Resumed".into()
        }
        Task::Save(_) | Task::Flush(..) => unreachable!(),
        Task::Backup(snapshot) => {
            write_named(root, MANUAL, &snapshot).map_err(|e| e.to_string())?;
            "Manual backup saved.".into()
        }
        Task::Export(chat) => export(root, ".json", |f| {
            Ok(serde_json::to_writer_pretty(f, &chat)?)
        })
        .map_err(|e| e.to_string())?,
        Task::Messages(chat) => export(root, ".txt", |f| {
            writeln!(f, "Molt conversation · messages only")?;
            for (role, text) in chat.session.messages() {
                let who = if role == crate::agent::Role::User {
                    "You"
                } else {
                    "Assistant"
                };
                writeln!(f, "\n{who}:")?;
                for line in text.lines() {
                    writeln!(f, "  {line}")?;
                }
            }
            Ok(())
        })
        .map_err(|e| e.to_string())?,
        Task::Recover => {
            let meta = fs::symlink_metadata(&path).map_err(|e| e.to_string())?;
            if !meta.is_file() {
                return Err("Manual backup must be a regular file.".into());
            }
            let backup: Versioned<Snapshot> =
                serde_json::from_reader(File::open(&path).map_err(|e| e.to_string())?)
                    .map_err(|e| e.to_string())?;
            if backup.schema != SCHEMA || backup.data.active >= backup.data.chats.len() {
                return Err("Unsupported backup.".into());
            }
            let mut chats = backup.data.chats;
            for chat in &mut chats {
                chat.session.restored()?;
                chat.id = ChatId::new_v4();
                chat.tree = None;
                chat.session.usage.clear();
                chat.session.limits.clear();
                chat.settled = true;
                chat.snoozed_until = None;
                chat.merged_tip = None;
                chat.trashed = true;
                chat.pinned = false;
                chat.title = format!("Recovered · {}", chat.title());
                chat.named = false;
            }
            return Ok((
                format!(
                    "{} copies added to Trash. Open a copy to restore it.",
                    chats.len()
                ),
                chats,
            ));
        }
        Task::Forget => {
            fs::remove_file(path).map_err(|e| e.to_string())?;
            "Manual backup removed.".into()
        }
    };
    Ok((message, Vec::new()))
}

pub type SaveAck = mpsc::Receiver<io::Result<()>>;

// A concurrent fork may hold a duplicate until exec. Unlock explicitly on
// both failed opens and worker shutdown instead of waiting for the last close.
struct StorageLock(File);

impl Drop for StorageLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

pub struct Store {
    pub root: std::path::PathBuf,
    tx: mpsc::Sender<Task>,
    queued: Arc<AtomicUsize>,
    updates: mpsc::Receiver<Update>,
    handle: thread::JoinHandle<()>,
}

fn write(root: &Path, saved: &Snapshot) -> io::Result<()> {
    write_named(root, "sessions.json", saved)
}
fn require_regular(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(meta) if !meta.is_file() => Err(io::Error::other(format!(
            "{} must be a regular file. Original left untouched.",
            path.display()
        ))),
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}
fn write_named(root: &Path, name: &str, saved: &Snapshot) -> io::Result<()> {
    require_regular(&root.join(name))?;
    let mut tmp = staging_file(root)?;
    serde_json::to_writer(
        &mut tmp,
        &Versioned {
            schema: SCHEMA,
            data: saved,
        },
    )?;
    tmp.as_file().sync_all()?;
    tmp.persist(root.join(name))?;
    Ok(())
}
fn load(root: &Path) -> Result<Snapshot, String> {
    let path = root.join("sessions.json");
    require_regular(&path).map_err(|e| e.to_string())?;
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Snapshot::default()),
        Err(e) => return Err(e.to_string()),
    };
    #[derive(Deserialize)]
    struct Header {
        #[serde(default)]
        schema: Option<u32>,
    }
    let decode_error = |e| format!("Cannot restore sessions.json: {e}");
    let header: Header = serde_json::from_slice(&bytes).map_err(decode_error)?;
    let mut saved: Snapshot = match header.schema {
        None => serde_json::from_slice(&bytes).map_err(decode_error)?,
        Some(SCHEMA) => {
            serde_json::from_slice::<Versioned<Snapshot>>(&bytes)
                .map_err(decode_error)?
                .data
        }
        Some(n) => {
            return Err(format!(
                "Unsupported sessions schema {n}. Update Molt before opening it."
            ));
        }
    };
    // Early 0.2 builds stored the CLI shortcut instead of its two independent settings.
    for model in std::iter::once(&mut saved.prefs.model)
        .chain(&mut saved.prefs.favorites)
        .chain(&mut saved.prefs.recent)
        .chain(saved.chats.iter_mut().map(|chat| &mut chat.session.model))
    {
        if model.effort == "ultracode" && model.supports_ultracode() {
            model.effort = "xhigh".into();
            model.ultracode = true;
        }
    }
    if saved
        .prefs
        .gateways
        .iter()
        .any(|m| m.provider.protocol().is_none() || !m.valid())
    {
        return Err("Invalid saved API route".into());
    }
    if saved.prefs.chatgpt.iter().any(|c| {
        !matches!(c.model.provider, crate::provider::Provider::ChatGPT(_))
            || !c.model.valid()
            || c.name.is_empty()
            || c.name.len() > 128
            || c.name.contains(char::is_control)
    }) {
        return Err("Invalid saved ChatGPT model".into());
    }
    if saved.active >= saved.chats.len()
        || !saved.prefs.model.valid()
        || !saved.prefs.turn_budgets.valid()
    {
        return Err("Invalid saved workspace".into());
    }
    // Never let duplicate IDs collapse two records into one on insertion.
    let mut ids = std::collections::HashSet::new();
    for chat in &mut saved.chats {
        while chat.id.is_nil() || !ids.insert(chat.id) {
            chat.id = ChatId::new_v4();
        }
        chat.session.restored()?;
    }
    if header.schema.is_none() {
        backup(root, &bytes)
            .map_err(|e| format!("Cannot back up legacy sessions to {BACKUP}: {e}"))?;
    }
    Ok(saved)
}
impl Store {
    pub fn open(root: &Path, ctx: Context) -> Result<(Self, Snapshot), String> {
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder
            .recursive(true)
            .create(root)
            .map_err(|e| e.to_string())?;
        // Opening a second window must not truncate anything before taking the lock.
        let lock_path = root.join("session.lock");
        require_regular(&lock_path).map_err(|e| e.to_string())?;
        let lock = File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .open(lock_path)
            .map_err(|e| e.to_string())?;
        lock.try_lock()
            .map_err(|_| "Another window owns Molt storage. This window is temporary.")?;
        let lock = StorageLock(lock);
        let saved = load(root)?;
        let (tx, rx) = mpsc::channel();
        let queued = Arc::new(AtomicUsize::new(0));
        let waiting = queued.clone();
        let (report, updates) = mpsc::channel();
        let root = root.to_path_buf();
        let location = root.clone();
        let handle = thread::spawn(move || {
            let mut failed = false;
            for task in rx {
                // As with a one-slot channel, an in-progress write frees the slot.
                waiting.fetch_sub(1, Ordering::Relaxed);
                let update = match task {
                    Task::Flush(snapshot, ack) => {
                        let _ = ack.send(write(&root, &snapshot));
                        continue;
                    }
                    Task::Save(snapshot) => match write(&root, &snapshot) {
                        Ok(()) if failed => {
                            failed = false;
                            Update::Recovered
                        }
                        Ok(()) => continue,
                        Err(e) => {
                            failed = true;
                            Update::SaveFailed(format!("Save failed, retrying: {e}"))
                        }
                    },
                    action => Update::Finished(manage(&root, action)),
                };
                let _ = report.send(update);
                ctx.request_repaint();
            }
            drop(lock);
        });
        Ok((
            Self {
                root: location,
                tx,
                queued,
                updates,
                handle,
            },
            saved,
        ))
    }
    pub fn save(&self, snapshot: Snapshot) -> bool {
        self.queue(Task::Save(snapshot))
    }
    pub fn save_before_run(&self, snapshot: Snapshot) -> SaveAck {
        let (reply, result) = mpsc::channel();
        // A stopped writer drops the reply sender, so the shell cannot start.
        self.queue(Task::Flush(Arc::new(snapshot), reply));
        result
    }
    pub fn queue(&self, task: Task) -> bool {
        // The UI is the only producer. Keep one waiting slot for ordinary saves
        // and Settings actions. Required writes always join the same FIFO here
        // so a later snapshot cannot overtake them while a shell worker waits.
        if !matches!(task, Task::Flush(..)) && self.queued.load(Ordering::Relaxed) != 0 {
            return false;
        }
        self.queued.fetch_add(1, Ordering::Relaxed);
        if self.tx.send(task).is_err() {
            self.queued.fetch_sub(1, Ordering::Relaxed);
            return false;
        }
        true
    }
    pub fn update(&self) -> Option<Update> {
        self.updates.try_recv().ok()
    }
    // Only during native shutdown. Acknowledge this exact save, not a previous
    // autosave, and keep the single-writer lock while the user frees disk space.
    pub fn finish(self, snapshot: Snapshot, mut retry: impl FnMut(&str) -> bool) {
        let snapshot = Arc::new(snapshot);
        loop {
            let (reply, result) = mpsc::channel();
            self.queue(Task::Flush(snapshot.clone(), reply));
            match result.recv() {
                Ok(Ok(())) => break,
                Ok(Err(e)) if retry(&e.to_string()) => continue,
                Ok(Err(_)) => break,
                Err(_) => {
                    retry("The storage worker stopped. Retry is unavailable.");
                    break;
                }
            }
        }
        drop(self.tx);
        let _ = self.handle.join();
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        agent::{Completion, Policy, Reply},
        provider::Provider,
    };
    use std::{collections::BTreeMap, path::PathBuf, sync::Mutex, time::Duration};

    // One shot per disposable profile. The test and its storage worker share
    // this map, but no lock is held during I/O or while a child is paused.
    #[derive(Clone, Copy, Debug, Serialize, Deserialize)]
    enum Point {
        Byte(usize),
        Sync,
        Synced,
    }
    type Fault = (Point, fn() -> io::Result<()>);
    static FAULTS: Mutex<BTreeMap<PathBuf, Fault>> = Mutex::new(BTreeMap::new());

    fn inject(root: &Path, point: Point, action: fn() -> io::Result<()>) {
        let previous = FAULTS.lock().unwrap().insert(root.into(), (point, action));
        assert!(
            previous.is_none(),
            "previous fault never reached the writer"
        );
    }

    pub(super) struct Staged {
        file: File,
        fault: Option<Fault>,
    }

    pub(super) fn staging_file(root: &Path) -> io::Result<tempfile::NamedTempFile<Staged>> {
        let (file, path) = tempfile::NamedTempFile::new_in(root)?.into_parts();
        let fault = FAULTS.lock().unwrap().remove(root);
        Ok(tempfile::NamedTempFile::from_parts(
            Staged { file, fault },
            path,
        ))
    }

    impl Staged {
        pub(super) fn sync_all(&self) -> io::Result<()> {
            if let Some((Point::Sync, action)) = self.fault {
                action()?;
            }
            self.file.sync_all()?;
            if let Some((Point::Synced, action)) = self.fault {
                action()?;
            }
            Ok(())
        }
    }

    impl Write for Staged {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            if let Some((Point::Byte(left), action)) = &mut self.fault {
                if *left == 0 {
                    action()?;
                }
                let n = self.file.write(&buf[..buf.len().min(*left)])?;
                *left -= n;
                return Ok(n);
            }
            self.file.write(buf)
        }

        fn flush(&mut self) -> io::Result<()> {
            self.file.flush()
        }
    }

    fn snapshot(root: &Path, draft: &str) -> Snapshot {
        let mut chat = Chat::new(root.into());
        chat.draft = draft.into();
        Snapshot {
            chats: vec![chat],
            ..Default::default()
        }
    }

    fn contents(root: &Path) -> BTreeMap<std::ffi::OsString, Vec<u8>> {
        fs::read_dir(root)
            .unwrap()
            .map(|entry| {
                let entry = entry.unwrap();
                (entry.file_name(), fs::read(entry.path()).unwrap())
            })
            .collect()
    }

    #[cfg(unix)]
    fn allow_access(root: &Path, allow: bool) {
        use std::os::unix::fs::PermissionsExt;
        let mode = match (root.is_dir(), allow) {
            (true, true) => 0o700,
            (true, false) => 0o500,
            (false, true) => 0o600,
            (false, false) => 0,
        };
        fs::set_permissions(root, fs::Permissions::from_mode(mode)).unwrap();
    }

    #[cfg(windows)]
    fn allow_access(root: &Path, allow: bool) {
        // Deny creating files in a directory or reading one file. The read-only
        // attribute on a Windows directory doesn't prevent file creation.
        let args = if allow {
            ["/remove:d", "*S-1-1-0"]
        } else if root.is_dir() {
            ["/deny", "*S-1-1-0:(WD)"]
        } else {
            ["/deny", "*S-1-1-0:(RD)"]
        };
        assert!(
            std::process::Command::new("icacls")
                .arg(root)
                .args(args)
                .status()
                .unwrap()
                .success()
        );
    }

    #[test]
    fn unwritable_folder_keeps_chats_and_recovers_without_reopening() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let old = snapshot(root, "original");
        write(root, &old).unwrap();
        manage(root, Task::Backup(old.clone())).unwrap();
        backup(root, &serde_json::to_vec(&old).unwrap()).unwrap();
        fs::write(root.join("session.lock"), b"keep").unwrap();
        let mut before = contents(root);

        allow_access(root, false);
        let denied = match File::create_new(root.join("probe")) {
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied => e.to_string(),
            Err(e) => panic!("unexpected permission probe failure: {e}"),
            Ok(_) => {
                allow_access(root, true);
                writeln!(
                    io::stderr(),
                    "SKIP unwritable_folder: this account can still create files (e.g. root)"
                )
                .unwrap();
                return;
            }
        };

        // The existing lock is writable. Keep the loaded chats and the worker
        // even though no new temporary file can be created yet.
        let (store, saved) = Store::open(root, Context::default()).unwrap();
        assert_eq!(saved.chats[0].draft, "original");
        let unchanged = || {
            // Windows prevents reading the lock file until the worker exits.
            for name in ["sessions.json", MANUAL, BACKUP] {
                assert_eq!(
                    fs::read(root.join(name)).unwrap(),
                    before[std::ffi::OsStr::new(name)]
                );
            }
        };
        let update = || store.updates.recv_timeout(Duration::from_secs(30)).unwrap();
        let new = snapshot(root, "unsaved");
        assert!(store.save(new.clone()));
        assert!(matches!(update(), Update::SaveFailed(e) if e.contains(&denied)));
        unchanged();
        let ack = store.save_before_run(new.clone()).recv().unwrap();
        assert!(ack.unwrap_err().to_string().contains(&denied));
        unchanged();
        assert!(store.queue(Task::Backup(new)));
        assert!(matches!(update(), Update::Finished(Err(e)) if e.contains(&denied)));
        unchanged();

        allow_access(root, true);
        assert!(store.save(snapshot(root, "latest")));
        assert!(matches!(update(), Update::Recovered));
        assert_eq!(load(root).unwrap().chats[0].draft, "latest");

        // Finish consumes the store. Deny creation again and decline retry.
        before.insert(
            "sessions.json".into(),
            fs::read(root.join("sessions.json")).unwrap(),
        );
        allow_access(root, false);
        let mut failure = None;
        store.finish(snapshot(root, "final"), |error| {
            failure = Some(error.to_owned());
            false
        });
        allow_access(root, true);
        assert!(failure.is_some_and(|e| e.contains(&denied)));
        assert_eq!(contents(root), before);
    }

    #[test]
    fn unreadable_sessions_prevent_opening_and_are_left_intact() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        write(root, &snapshot(root, "original")).unwrap();
        fs::write(root.join("session.lock"), b"keep").unwrap();
        let before = contents(root);
        let path = root.join("sessions.json");
        allow_access(&path, false);
        let denied = match fs::read(&path) {
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied => e.to_string(),
            Err(e) => panic!("unexpected read probe failure: {e}"),
            Ok(_) => {
                allow_access(&path, true);
                writeln!(io::stderr(), "SKIP unreadable_sessions: this account can still read protected files (e.g. root)").unwrap();
                return;
            }
        };
        let opened = Store::open(root, Context::default());
        allow_access(&path, true);
        assert!(opened.is_err_and(|e| e.contains(&denied)));
        assert_eq!(contents(root), before);
    }

    #[test]
    fn publishing_replaces_sessions_and_manual_backup_without_writing_in_place() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let save_both = |draft| {
            let saved = snapshot(root, draft);
            write(root, &saved).unwrap();
            manage(root, Task::Backup(saved)).unwrap();
        };
        save_both("first");
        let original = contents(root);
        // An in-place copy after a successful sync also changes these links.
        for name in ["sessions.json", MANUAL] {
            fs::hard_link(root.join(name), root.join(format!("{name}.old"))).unwrap();
        }
        save_both("second");
        for name in ["sessions.json", MANUAL] {
            let previous = &original[std::ffi::OsStr::new(name)];
            assert_eq!(
                &fs::read(root.join(format!("{name}.old"))).unwrap(),
                previous
            );
            let bytes = fs::read(root.join(name)).unwrap();
            assert_ne!(&bytes, previous);
            let saved: Versioned<Snapshot> = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(saved.data.chats[0].draft, "second");
        }
    }

    #[test]
    fn full_disk_preserves_snapshots_and_reports_failure_then_recovery() {
        fn full() -> io::Result<()> {
            Err(io::Error::new(io::ErrorKind::StorageFull, "disk full"))
        }
        for point in [Point::Byte(37), Point::Sync] {
            let tmp = tempfile::tempdir().unwrap();
            let root = tmp.path();
            let path = root.join("sessions.json");
            let old = snapshot(root, "last good");
            let legacy = serde_json::to_vec(&old).unwrap();
            fs::write(&path, &legacy).unwrap();

            // No partial migration backup, even on the very first upgrade.
            inject(root, point, full);
            assert!(
                Store::open(root, Context::default())
                    .is_err_and(|e| e.contains(BACKUP) && e.contains("disk full"))
            );
            assert_eq!(fs::read(&path).unwrap(), legacy);
            assert!(!root.join(BACKUP).exists());
            let (store, saved) = Store::open(root, Context::default()).unwrap();
            assert_eq!(saved.chats[0].draft, "last good");
            store.save_before_run(saved).recv().unwrap().unwrap();
            manage(root, Task::Backup(old)).unwrap();
            let original = fs::read(&path).unwrap();
            let new = snapshot(root, "after retry");

            inject(root, point, full);
            assert!(store.save(new.clone()));
            let update = || store.updates.recv_timeout(Duration::from_secs(30)).unwrap();
            assert!(matches!(update(), Update::SaveFailed(e) if e.contains("disk full")));
            assert_eq!(fs::read(&path).unwrap(), original);

            inject(root, point, full);
            let ack = store.save_before_run(new.clone()).recv().unwrap();
            assert_eq!(ack.unwrap_err().kind(), io::ErrorKind::StorageFull);
            assert_eq!(fs::read(&path).unwrap(), original);

            inject(root, point, full);
            assert!(store.queue(Task::Backup(new.clone())));
            assert!(matches!(update(), Update::Finished(Err(e)) if e.contains("disk full")));
            assert_eq!(fs::read(root.join(MANUAL)).unwrap(), original);
            assert_eq!(fs::read(&path).unwrap(), original);

            assert!(store.save(new.clone()));
            assert!(matches!(update(), Update::Recovered));
            assert_eq!(load(root).unwrap().chats[0].draft, "after retry");
            assert!(store.queue(Task::Backup(new.clone())));
            assert!(matches!(update(), Update::Finished(Ok(_))));
            assert_eq!(
                fs::read(root.join(MANUAL)).unwrap(),
                fs::read(&path).unwrap()
            );
            store.finish(new, |e| panic!("{e}"));
            assert_eq!(fs::read(root.join(BACKUP)).unwrap(), legacy);
        }
    }

    #[derive(Clone, Copy, Debug, Serialize, Deserialize)]
    enum Stop {
        Migration(Point),
        Save(Point),
        Manual(Point),
        Committed,
    }

    // Signal the exact boundary on a pipe. The parent either kills us here
    // or closes stdin on failure, so no sleeping or orphaned writer is needed.
    fn pause() -> io::Result<()> {
        writeln!(io::stdout(), "writer paused")?;
        io::stdout().flush()?;
        let mut line = String::new();
        io::stdin().read_line(&mut line)?;
        panic!("parent exited without killing the writer")
    }

    fn writer_child(root: &Path, stop: Stop) {
        if let Stop::Migration(point) = stop {
            inject(root, point, pause);
        }
        let (store, mut saved) = Store::open(root, Context::default()).unwrap();
        for draft in ["first", "second", "committed 🦀"] {
            saved.chats[0].draft = draft.into();
            store
                .save_before_run(saved.clone())
                .recv()
                .unwrap()
                .unwrap();
        }
        saved.chats[0].draft = "in flight".repeat(1024);
        match stop {
            Stop::Migration(_) => panic!("missed migration"),
            Stop::Committed => pause().unwrap(),
            Stop::Save(point) => {
                inject(root, point, pause);
                store.save_before_run(saved).recv().unwrap().unwrap();
            }
            Stop::Manual(point) => {
                inject(root, point, pause);
                assert!(store.queue(Task::Backup(saved)));
                store.updates.recv().unwrap();
            }
        }
        panic!("missed {stop:?}");
    }

    const CHILD: &str = "MOLT_STORE_TEST_CHILD";

    fn kill_writer(stop: Stop) {
        use std::{
            io::BufRead,
            process::{Command, Stdio},
        };

        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let mut old = snapshot(root, "legacy");
        let session = &mut old.chats[0].session;
        session.submit("fixture".into(), None);
        session.receive(Ok(Reply::Model(Completion::shell(
            "echo fixture".into(),
            2,
        ))));
        assert!(session.review().is_some());
        let legacy = serde_json::to_vec(&old).unwrap();
        fs::write(root.join("sessions.json"), &legacy).unwrap();
        fs::write(root.join("session.lock"), b"do not truncate").unwrap();
        manage(root, Task::Backup(old.clone())).unwrap();
        let mut expected = contents(root);
        if !matches!(stop, Stop::Migration(_)) {
            old.chats[0].draft = "committed 🦀".into();
            expected.insert(BACKUP.into(), legacy.clone());
            let bytes = serde_json::to_vec(&Versioned {
                schema: SCHEMA,
                data: &old,
            })
            .unwrap();
            expected.insert("sessions.json".into(), bytes);
        }

        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "store::tests::killed_saves", "--nocapture"])
            .env(CHILD, serde_json::to_string(&(root, stop)).unwrap())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let output = io::BufReader::new(child.stdout.take().unwrap());
        if !output
            .lines()
            .any(|line| line.unwrap().ends_with("writer paused"))
        {
            panic!("{stop:?} not reached: {:?}", child.wait());
        }
        // In particular, opening during migration must not even try to load
        // the legacy profile (that would publish a backup behind the owner's back).
        let second = Store::open(root, Context::default());
        child.kill().unwrap();
        assert!(!child.wait().unwrap().success());
        assert!(second.is_err_and(|e| e.contains("Another window owns Molt storage")));

        let mut files = contents(root);
        for (name, bytes) in expected {
            assert_eq!(files.remove(&name).unwrap(), bytes, "{stop:?}: {name:?}");
        }
        let sizes: Vec<_> = files.values().map(Vec::len).collect();
        eprintln!(
            "{stop:?}: {} temporary file(s), sizes in bytes {sizes:?}",
            files.len()
        );
        if matches!(stop, Stop::Committed) {
            assert!(files.is_empty());
        }
        let (store, mut reopened) = Store::open(root, Context::default()).unwrap();
        assert_eq!(reopened.chats[0].draft, old.chats[0].draft);
        let session = &mut reopened.chats[0].session;
        assert_eq!(session.history[0].text, "fixture");
        assert!(session.review().is_none() && session.approve(1).is_none());
        assert_eq!(fs::read(root.join(BACKUP)).unwrap(), legacy);
        store.finish(reopened, |e| panic!("{e}"));
        for (name, bytes) in files {
            assert_eq!(fs::read(root.join(name)).unwrap(), bytes);
        }
    }

    #[test]
    fn killed_saves() {
        if let Ok(args) = std::env::var(CHILD) {
            let (root, stop): (PathBuf, Stop) = serde_json::from_str(&args).unwrap();
            return writer_child(&root, stop);
        }
        for point in [
            Point::Byte(0),
            Point::Byte(1),
            Point::Byte(37),
            Point::Byte(512),
            Point::Sync,
            Point::Synced,
        ] {
            kill_writer(Stop::Save(point));
            kill_writer(Stop::Manual(point));
            kill_writer(Stop::Migration(point));
        }
    }

    #[test]
    fn second_window_cannot_write_until_the_owner_dies() {
        kill_writer(Stop::Committed);
    }

    #[test]
    fn old_modes_and_preferences_never_expand_project_access() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        assert!(load(dir).unwrap().prefs.share_reads);
        let snapshot = Snapshot {
            chats: vec![Chat::new(dir.into()); 3],
            ..Default::default()
        };
        let mut data = serde_json::to_value(snapshot).unwrap();
        let prefs = data["prefs"].as_object_mut().unwrap();
        prefs.remove("share_reads");
        prefs.remove("turn_budgets");
        prefs.remove("start_plan");
        prefs.remove("start_chat_only");
        prefs.insert("plan".into(), true.into());
        for (index, mode) in ["Ask", "Inspect", "Plan"].into_iter().enumerate() {
            data["chats"][index]["session"]["policy"] = mode.into();
        }
        fs::write(
            dir.join("sessions.json"),
            serde_json::json!({"schema":1,"data":data}).to_string(),
        )
        .unwrap();
        let mut old = load(dir).unwrap();
        assert_eq!(old.prefs.policy(), Policy::ChatOnly);
        assert_eq!(old.prefs.turn_budgets.manual, 32);
        assert_eq!(old.prefs.turn_budgets.auto, 200);
        assert_eq!(old.prefs.turn_budgets.max_usd, None);
        old.prefs.turn_budgets.auto = 81;
        old.prefs.turn_budgets.max_usd = Some(1.25);
        assert_eq!(old.chats[0].session.policy, Policy::Manual);
        assert_eq!(old.chats[1].session.policy, Policy::Manual);
        assert_eq!(old.chats[2].session.policy, Policy::ChatOnly);
        assert!(!old.prefs.share_reads);
        write(dir, &old).unwrap();
        assert!(!load(dir).unwrap().prefs.share_reads);
        old.prefs.share_reads = true;
        old.chats[0].session.policy = Policy::Plan;
        write(dir, &old).unwrap();
        let restored = load(dir).unwrap();
        assert!(restored.prefs.share_reads);
        assert_eq!(restored.prefs.turn_budgets.auto, 81);
        assert_eq!(restored.prefs.turn_budgets.max_usd, Some(1.25));
        assert_eq!(restored.chats[0].session.policy, Policy::Plan);
        assert_eq!(restored.chats[2].session.policy, Policy::ChatOnly);
    }
    #[test]
    fn upgrades_keep_the_chosen_theme_and_new_installs_follow_the_system() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let new = load(dir).unwrap().prefs;
        assert!(new.follow_system && !new.light);
        for light in [false, true] {
            let mut snapshot = Snapshot {
                chats: vec![Chat::new(dir.into())],
                ..Default::default()
            };
            snapshot.prefs.light = light;
            let mut data = serde_json::to_value(&snapshot).unwrap();
            data["prefs"]
                .as_object_mut()
                .unwrap()
                .remove("follow_system");
            fs::write(
                dir.join("sessions.json"),
                serde_json::json!({"schema":1,"data":data}).to_string(),
            )
            .unwrap();
            let mut old = load(dir).unwrap();
            assert!(!old.prefs.follow_system);
            assert_eq!(old.prefs.light, light);
            // Following is saved, and earlier builds still find the theme in use.
            old.prefs.follow_system = true;
            write(dir, &old).unwrap();
            assert!(load(dir).unwrap().prefs.follow_system);
            let saved: serde_json::Value =
                serde_json::from_slice(&fs::read(dir.join("sessions.json")).unwrap()).unwrap();
            assert_eq!(saved["data"]["prefs"]["light"], light);
        }
    }
    #[test]
    fn upgrade_is_repeatable_and_future_data_is_never_overwritten() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let path = dir.join("sessions.json");
        let mut saved = Snapshot {
            chats: vec![Chat::new(dir.to_owned())],
            ..Default::default()
        };
        saved.chats[0].draft = "legacy".into();
        let mut data = serde_json::to_value(saved).unwrap();
        data["chats"][0].as_object_mut().unwrap().remove("id");
        let session = data["chats"][0]["session"].as_object_mut().unwrap();
        session.remove("prefix");
        session.insert("memory".into(), "summary".into());
        let original = data.to_string();
        fs::write(&path, &original).unwrap();
        // Crash between backup and first save: loading again must be safe.
        load(dir).unwrap();
        let migrated = load(dir).unwrap();
        assert_eq!(migrated.chats[0].session.context().items[0].text, "summary");
        write(dir, &migrated).unwrap();
        assert_eq!(fs::read_to_string(dir.join(BACKUP)).unwrap(), original);
        assert_eq!(load(dir).unwrap().chats[0].draft, "legacy");
        assert!(serde_json::from_slice::<Snapshot>(&fs::read(&path).unwrap()).is_err());
        for invalid in [r#"{"schema":2,"data":{}}"#, r#"{"schema":1,"data":null}"#] {
            fs::write(&path, invalid).unwrap();
            assert!(Store::open(dir, Context::default()).is_err());
            assert_eq!(fs::read_to_string(&path).unwrap(), invalid);
        }
        data["chats"][0]["draft"] = "different".into();
        fs::write(&path, data.to_string()).unwrap();
        assert!(load(dir).is_err());
        assert_eq!(fs::read_to_string(dir.join(BACKUP)).unwrap(), original);
    }
    #[test]
    fn schema_one_repairs_missing_and_duplicate_chat_ids_once() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let chat = Chat::new(dir.into());
        let original = chat.id;
        let saved = Snapshot {
            chats: vec![chat; 4],
            active: 2,
            ..Default::default()
        };
        let mut data = serde_json::to_value(saved).unwrap();
        data["chats"][1].as_object_mut().unwrap().remove("id");
        data["chats"][2]["draft"] = "selected duplicate".into();
        data["chats"][3]["id"] = ChatId::nil().to_string().into();
        let envelope = serde_json::json!({"schema":1,"data":data});
        fs::write(dir.join("sessions.json"), envelope.to_string()).unwrap();
        let migrated = load(dir).unwrap();
        let ids = |s: &Snapshot| s.chats.iter().map(|chat| chat.id).collect::<Vec<_>>();
        let assigned = ids(&migrated);
        assert_eq!(assigned[0], original);
        assert!(!assigned.contains(&ChatId::nil()));
        assert_eq!(
            assigned
                .iter()
                .collect::<std::collections::HashSet<_>>()
                .len(),
            4
        );
        write(dir, &migrated).unwrap();
        let reopened = load(dir).unwrap();
        assert_eq!(ids(&reopened), assigned);
        assert_eq!(reopened.chats[reopened.active].draft, "selected duplicate");
    }
    #[test]
    fn legacy_ultracode_migrates_without_consent() {
        let tmp = tempfile::tempdir().unwrap();
        let mut saved = Snapshot::default();
        saved.prefs.model = crate::Model::new(crate::provider::Provider::Claude);
        saved.prefs.model.effort = "ultracode".into();
        saved.prefs.recent.push(saved.prefs.model.clone());
        let mut chat = Chat::new(tmp.path().to_owned());
        chat.session.model = saved.prefs.model.clone();
        saved.chats.push(chat);
        let data = serde_json::to_string(&saved)
            .unwrap()
            .replace(r#","ultracode":false"#, "");
        fs::write(tmp.path().join("sessions.json"), data).unwrap();
        let loaded = load(tmp.path()).unwrap();
        for m in [
            &loaded.prefs.model,
            &loaded.prefs.recent[0],
            &loaded.chats[0].session.model,
        ] {
            assert_eq!(m.effort, "xhigh");
            assert!(m.ultracode && !m.authorized(None));
        }
    }
    #[test]
    fn schema_one_without_gateway_profiles_upgrades_and_reopens_disconnected_chats() {
        use crate::provider::{Consent, Gateway, Protocol};
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let mut data = serde_json::to_value(Snapshot {
            chats: vec![Chat::new(root.into())],
            ..Snapshot::default()
        })
        .unwrap();
        data["prefs"].as_object_mut().unwrap().remove("gateways");
        let path = root.join("sessions.json");
        fs::write(
            &path,
            serde_json::json!({"schema":1,"data":data}).to_string(),
        )
        .unwrap();
        let mut old = load(root).unwrap();
        assert!(old.prefs.gateways.is_empty());
        let g = Gateway {
            port: 12345,
            protocol: Protocol::OpenAI,
        };
        let m = g.model("fixture-model").unwrap();
        old.prefs.gateways.push(m.clone());
        old.chats[0].session.model = m.clone();
        old.chats[0]
            .session
            .submit("task".into(), Some(Consent::Api(g)));
        write(root, &old).unwrap();
        let mut saved = load(root).unwrap();
        assert!(saved.prefs.enabled(&m));
        assert!(!fs::read_to_string(&path).unwrap().contains("consent"));
        saved.prefs.forget_gateway(&m);
        write(root, &saved).unwrap();
        let restored = load(root).unwrap();
        assert_eq!(restored.chats[0].session.model, m);
        assert!(!restored.prefs.enabled(&m));
        assert_eq!(restored.chats[0].session.history[0].text, "task");
    }
    #[test]
    fn exports_and_backup_recovery_cannot_restore_authority_or_replace_the_workspace() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let mut chat = Chat::new(dir.to_owned());
        chat.draft = "unsent fixture".into();
        chat.session.policy = Policy::Manual;
        chat.session.submit("task".into(), None);
        chat.session.receive(Ok(Reply::Model(Completion::shell(
            "echo fixture".to_owned(),
            2,
        ))));
        assert!(chat.session.review().is_some());
        let saved = Snapshot {
            chats: vec![chat.clone()],
            ..Default::default()
        };
        write(dir, &saved).unwrap();
        let original = fs::read(dir.join("sessions.json")).unwrap();
        manage(dir, Task::Backup(saved.clone())).unwrap();
        manage(dir, Task::Backup(saved)).unwrap();
        let (_, copies) = manage(dir, Task::Recover).unwrap();
        let copy = &copies[0];
        assert_ne!(copy.id, chat.id);
        let (_, more) = manage(dir, Task::Recover).unwrap();
        assert_ne!(copy.id, more[0].id);
        assert!(copy.trashed && copy.settled && copy.session.review().is_none());
        assert_eq!(copy.session.policy, Policy::Manual);
        assert!(copy.session.usage.is_empty());
        assert_eq!(copy.draft, "unsent fixture");
        let (note, _) = manage(dir, Task::Export(Box::new(chat))).unwrap();
        let text = fs::read_to_string(note.strip_prefix("Exported to ").unwrap()).unwrap();
        assert!(text.contains("unsent fixture") && !text.contains("echo fixture"));
        fs::write(dir.join(MANUAL), b"{").unwrap();
        assert!(manage(dir, Task::Recover).is_err());
        manage(dir, Task::Forget).unwrap();
        assert!(!dir.join(MANUAL).exists());
        assert_eq!(fs::read(dir.join("sessions.json")).unwrap(), original);
    }
    #[test]
    fn retired_preview_snapshot_keeps_history_default_and_draft_without_dispatch() {
        use crate::provider::{Consent, Protocol};
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().canonicalize().unwrap();
        let mut chat = Chat::new(dir.clone());
        chat.draft = "private draft".into();
        chat.session.submit("old conversation".into(), None);
        chat.session.meter.details.cli_calls = 3;
        let mut data = serde_json::to_value(Snapshot {
            chats: vec![chat],
            ..Default::default()
        })
        .unwrap();
        let legacy = serde_json::json!({"provider":{"ChatGPT":3},"id":"gpt-5.4","effort":"auto"});
        data["prefs"]["model"] = legacy.clone();
        data["prefs"]["favorites"] = serde_json::json!([legacy]);
        data["chats"][0]["session"]["model"] = legacy;
        fs::write(
            dir.join("sessions.json"),
            serde_json::to_vec(&serde_json::json!({"schema":1,"data":data})).unwrap(),
        )
        .unwrap();
        let mut saved = load(&dir).unwrap();
        assert_eq!(saved.prefs.model.provider, Provider::ChatGPT(3));
        assert!(!saved.prefs.enabled(&saved.prefs.model));
        let session = &mut saved.chats[0].session;
        assert_eq!(session.model, saved.prefs.model);
        for grant in [None, Some(Consent::Direct(Protocol::OpenAI))] {
            assert!(
                session
                    .submit("don't send".into(), grant)
                    .run_with(&std::sync::atomic::AtomicBool::new(false), |_, _| panic!(
                        "legacy inference"
                    ))
                    .is_err()
            );
        }
        assert_eq!(session.history.len(), 1);
        assert_eq!(session.history[0].text, "old conversation");
        write(&dir, &saved).unwrap();
        let restored = load(&dir).unwrap();
        assert_eq!(restored.chats[0].draft, "private draft");
        assert_eq!(restored.chats[0].session.meter.details.cli_calls, 3);
        assert_eq!(
            serde_json::to_value(restored.prefs.favorites[0].provider).unwrap(),
            serde_json::json!({"ChatGPT":3})
        );
    }
    #[test]
    fn restart_chat_only_round_trips_parent_and_fork_through_the_desktop_store() {
        use crate::provider::Consent;
        for provider in [Provider::OpenAI, Provider::ClaudeCode] {
            let tmp = tempfile::tempdir().unwrap();
            let dir = tmp.path().canonicalize().unwrap();
            let ctx = Context::default();
            let mut chat = Chat::new(dir.clone());
            let grant = (provider == Provider::ClaudeCode).then_some(Consent::ClaudePlan);
            chat.session.model = crate::Model::new(provider);
            chat.session.policy = Policy::ChatOnly;
            chat.session.submit("give a marker".into(), grant);
            chat.session.receive(Ok(Reply::Model(
                Completion::answer("CHAT-42".into()).unwrap(),
            )));
            chat.session.submit("travelogue".into(), grant);
            chat.session.end("Stopped".into());
            let mut fork = Chat::new(dir.clone());
            fork.session = chat.session.fork().unwrap();
            fork.session.submit("resume".into(), grant);
            fork.session.receive(Ok(Reply::Model(
                Completion::answer("FORK-47".into()).unwrap(),
            )));
            let mut saved = Snapshot {
                chats: vec![chat, fork],
                ..Default::default()
            };
            let before = saved
                .chats
                .iter()
                .map(|c| c.session.preview("first marker?").unwrap())
                .collect::<Vec<_>>();
            assert!(
                before[0].contains("CHAT-42")
                    && before[0].contains("travelogue")
                    && !before[0].contains("FORK-47")
            );
            assert!(before[1].contains("FORK-47"));
            for _ in 0..2 {
                let (store, _) = Store::open(&dir, ctx.clone()).unwrap();
                store.finish(saved, |e| panic!("{e}"));
                saved = load(&dir).unwrap();
                for (c, expected) in saved.chats.iter().zip(&before) {
                    assert_eq!(c.session.preview("first marker?").unwrap(), *expected);
                    assert!(c.session.review().is_none());
                }
            }
        }
    }

    #[test]
    fn final_write_failure_can_be_retried_without_releasing_the_lock() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let ctx = Context::default();
        let (store, _) = Store::open(root, ctx.clone()).unwrap();
        let path = root.join("sessions.json");
        fs::create_dir(&path).unwrap();
        let mut chat = Chat::new(root.into());
        chat.draft = "last keystroke".into();
        let mut retries = 0;
        store.finish(
            Snapshot {
                chats: vec![chat],
                ..Default::default()
            },
            |error| {
                assert!(!error.is_empty());
                retries += 1;
                fs::remove_dir(&path).unwrap();
                assert!(Store::open(root, ctx.clone()).is_err());
                true
            },
        );
        assert_eq!(retries, 1);
        assert_eq!(load(root).unwrap().chats[0].draft, "last keystroke");
    }
    #[cfg(unix)]
    #[test]
    fn linked_or_special_session_files_are_never_loaded_or_replaced() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let path = root.join("sessions.json");
        std::os::unix::fs::symlink(root.join("missing"), &path).unwrap();
        assert!(Store::open(root, Context::default()).is_err());
        assert!(write(root, &Snapshot::default()).is_err());
        assert!(path.is_symlink());
        fs::remove_file(&path).unwrap();
        let lock = root.join("session.lock");
        fs::remove_file(&lock).unwrap();
        std::os::unix::fs::symlink(root.join("missing"), &lock).unwrap();
        assert!(Store::open(root, Context::default()).is_err());
        assert!(!root.join("missing").exists());
        let _socket = std::os::unix::net::UnixListener::bind(&path).unwrap();
        assert!(load(root).is_err_and(|e| e.contains("regular file")));
    }
    #[test]
    fn restore_drafts_not_authority() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().canonicalize().unwrap();
        let (store, _) = Store::open(&dir, Context::default()).unwrap();
        assert!(Store::open(&dir, Context::default()).is_err());
        let mut chat = Chat::new(dir.clone());
        chat.draft = "draft".into();
        chat.pinned = true;
        chat.session.policy = Policy::Manual;
        chat.session.submit("task".into(), None);
        chat.session.receive(Ok(Reply::Model(Completion::shell(
            "echo test".to_owned(),
            10,
        ))));
        assert!(chat.session.review().is_some());
        store.finish(
            Snapshot {
                chats: vec![chat],
                ..Default::default()
            },
            |e| panic!("{e}"),
        );
        let mut saved = load(&dir).unwrap();
        let c = &mut saved.chats[0];
        assert!(c.pinned);
        assert_eq!(c.draft, "draft");
        assert!(c.session.approve(1).is_none());
        assert_eq!(c.session.policy, Policy::Manual);
        assert_eq!(c.session.history[0].text, "task");
        fs::write(dir.join("sessions.json"), "bad").unwrap();
        assert!(Store::open(&dir, Context::default()).is_err());
    }
}
