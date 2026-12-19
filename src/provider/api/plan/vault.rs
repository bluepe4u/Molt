//! No provider files, environment variables or credential fallback. The lock has
//! no contents. Rotation must be exclusive even between desktop and headless.
use super::*;
use std::fs::{self, File};
use uuid::Uuid;

const SERVICE: &str = "com.bluepe4u.Molt.chatgpt.v1";
const FAILED: &str =
    "Could not access Molt’s ChatGPT credentials. Unlock the OS credential store and try again.";
const CHUNK: usize = 2000; // below the Windows generic credential blob limit
const MAX: usize = 64 * 1024;

pub(super) fn lock(stop: &AtomicBool) -> Result<File, String> {
    if cfg!(test) {
        return Err("Real credentials disabled in tests".into());
    }
    let root = std::env::home_dir().ok_or(FAILED)?.join(".molt");
    let mut dir = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        dir.mode(0o700);
    }
    dir.recursive(true).create(&root).map_err(|_| FAILED)?;
    let file = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join("chatgpt.lock"))
        .map_err(|_| FAILED)?;
    let start = std::time::Instant::now();
    loop {
        check(stop)?;
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(fs::TryLockError::WouldBlock) if start.elapsed() < Duration::from_secs(25) => {
                std::thread::sleep(Duration::from_millis(50))
            }
            _ => return Err("ChatGPT credentials are busy or unavailable.".into()),
        }
    }
}

pub(super) trait Vault {
    fn get(&self, name: &str) -> Result<Option<Zeroizing<Vec<u8>>>, String>;
    fn put(&self, name: &str, value: &[u8]) -> Result<(), String>;
    fn delete(&self, name: &str) -> Result<(), String>;
}
pub(super) struct System;
fn entry(name: &str) -> Result<keyring::Entry, String> {
    if cfg!(test) {
        return Err(FAILED.into());
    }
    keyring::Entry::new(SERVICE, name).map_err(|_| FAILED.into())
}
impl Vault for System {
    fn get(&self, name: &str) -> Result<Option<Zeroizing<Vec<u8>>>, String> {
        match entry(name)?.get_secret() {
            Ok(bytes) => Ok(Some(Zeroizing::new(bytes))),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(_) => Err(FAILED.into()),
        }
    }
    fn put(&self, name: &str, value: &[u8]) -> Result<(), String> {
        entry(name)?.set_secret(value).map_err(|_| FAILED.into())
    }
    fn delete(&self, name: &str) -> Result<(), String> {
        match entry(name)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(_) => Err(FAILED.into()),
        }
    }
}

// Commit a complete new generation by replacing one small pointer last.
#[derive(Deserialize, Serialize)]
struct Generation {
    id: Uuid,
    size: usize,
}
impl Generation {
    fn name(&self, i: usize) -> String {
        format!("{}-{i}", self.id)
    }
    fn clear(&self, v: &impl Vault) -> Result<(), String> {
        let mut result = Ok(());
        for i in 0..self.size.div_ceil(CHUNK) {
            if v.delete(&self.name(i)).is_err() {
                result = Err(FAILED.into());
            }
        }
        result
    }
}
fn current(v: &impl Vault) -> Result<Option<Generation>, String> {
    let Some(raw) = v.get("current")? else {
        return Ok(None);
    };
    let g: Generation = serde_json::from_slice(&raw).map_err(|_| FAILED)?;
    if !(1..=MAX).contains(&g.size) {
        return Err(FAILED.into());
    }
    Ok(Some(g))
}
pub(super) fn load(v: &impl Vault) -> Result<Option<Account>, String> {
    let Some(g) = current(v)? else {
        return Ok(None);
    };
    let mut bytes = Zeroizing::new(Vec::with_capacity(g.size));
    for i in 0..g.size.div_ceil(CHUNK) {
        let part = v.get(&g.name(i))?.ok_or(FAILED)?;
        if part.len() != CHUNK.min(g.size - bytes.len()) {
            return Err(FAILED.into());
        }
        bytes.extend_from_slice(&part);
    }
    let account: Account = serde_json::from_slice(&bytes).map_err(|_| FAILED)?;
    if account.host.is_nil()
        || account.registration.as_ref().is_some_and(|r| {
            !valid_client(&r.client_id)
                || r.subject.is_empty()
                || r.tokens.as_ref().is_some_and(|t| !t.valid())
        })
    {
        return Err(FAILED.into());
    }
    Ok(Some(account))
}
pub(super) fn save(v: &impl Vault, a: &Account) -> Result<(), String> {
    let previous = current(v)?;
    let bytes = Zeroizing::new(serde_json::to_vec(a).map_err(|_| FAILED)?);
    if bytes.len() > MAX {
        return Err(FAILED.into());
    }
    let next = Generation {
        id: Uuid::new_v4(),
        size: bytes.len(),
    };
    let commit = || {
        for (i, part) in bytes.chunks(CHUNK).enumerate() {
            v.put(&next.name(i), part)?;
        }
        v.put("current", &serde_json::to_vec(&next).map_err(|_| FAILED)?)
    };
    if let Err(e) = commit() {
        let _ = next.clear(v);
        return Err(e);
    }
    if let Some(old) = previous {
        old.clear(v)?;
    }
    Ok(())
}
