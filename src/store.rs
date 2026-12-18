//! Atomic desktop snapshots. A live worker, review or grant is never restorable.
use crate::{Chat, Preferences};
use eframe::egui::Context;
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io,
    path::Path,
    sync::mpsc,
    thread,
};

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct Snapshot {
    pub chats: Vec<Chat>,
    pub active: usize,
    pub prefs: Preferences,
}

pub struct Store {
    tx: mpsc::SyncSender<Snapshot>,
    errors: mpsc::Receiver<String>,
    handle: thread::JoinHandle<()>,
}

fn write(root: &Path, saved: &Snapshot) -> io::Result<()> {
    let mut tmp = tempfile::NamedTempFile::new_in(root)?;
    serde_json::to_writer(&mut tmp, saved)?;
    tmp.as_file().sync_all()?;
    tmp.persist(root.join("sessions.json"))?;
    Ok(())
}
fn load(root: &Path) -> Result<Snapshot, String> {
    let path = root.join("sessions.json");
    let bytes = match fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Snapshot::default()),
        Err(e) => return Err(e.to_string()),
    };
    let mut saved: Snapshot =
        serde_json::from_slice(&bytes).map_err(|e| format!("Cannot restore sessions.json: {e}"))?;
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
    if saved.active >= saved.chats.len() || !saved.prefs.model.valid() {
        return Err("Invalid saved workspace".into());
    }
    for chat in &mut saved.chats {
        chat.session.restored()?;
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
        let lock = File::create(root.join("session.lock")).map_err(|e| e.to_string())?;
        lock.try_lock()
            .map_err(|_| "Another window owns Molt storage. This window is temporary.")?;
        let saved = load(root)?;
        let (tx, rx) = mpsc::sync_channel(1);
        let (report, errors) = mpsc::channel();
        let root = root.to_path_buf();
        let handle = thread::spawn(move || {
            let _lock = lock;
            for snapshot in rx {
                if let Err(e) = write(&root, &snapshot) {
                    let _ = report.send(format!("Session save failed: {e}"));
                    ctx.request_repaint();
                }
            }
        });
        Ok((Self { tx, errors, handle }, saved))
    }
    pub fn save(&self, snapshot: Snapshot) -> bool {
        self.tx.try_send(snapshot).is_ok()
    }
    pub fn error(&self) -> Option<String> {
        self.errors.try_recv().ok()
    }
    pub fn finish(self, snapshot: Snapshot) {
        let _ = self.tx.send(snapshot);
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
    #[test]
    fn legacy_ultracode_migrates_without_consent() {
        let tmp = tempfile::tempdir().unwrap();
        let mut saved = Snapshot::default();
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
    fn restore_drafts_not_authority() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().canonicalize().unwrap();
        let (store, _) = Store::open(&dir, Context::default()).unwrap();
        assert!(Store::open(&dir, Context::default()).is_err());
        let mut chat = Chat::new(dir.clone());
        chat.draft = "draft".into();
        chat.pinned = true;
        chat.session.policy = Policy::Inspect;
        chat.session.model.provider = Provider::Studio;
        chat.session.submit("task".into(), None);
        let cmd = serde_json::json!({"molt":"shell","command":"echo test","timeout_s":10});
        let c = serde_json::json!({"type":"result","subtype":"success","is_error":false,"stop_reason":"end_turn","result":cmd.to_string()});
        chat.session
            .receive(Completion::parse(&c.to_string()).map(Reply::Model));
        assert!(chat.session.review().is_some());
        store.finish(Snapshot {
            chats: vec![chat],
            ..Default::default()
        });
        let mut saved = load(&dir).unwrap();
        let c = &mut saved.chats[0];
        assert!(c.pinned);
        assert_eq!(c.draft, "draft");
        assert!(c.session.approve(1).is_none());
        assert_eq!(c.session.policy, Policy::Ask);
        assert_eq!(c.session.history[0].text, "task");
        fs::write(dir.join("sessions.json"), "bad").unwrap();
        assert!(Store::open(&dir, Context::default()).is_err());
    }
}
