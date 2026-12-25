//! No provider files, environment variables or credential fallback. The lock has
//! no contents. Rotation must be exclusive even between desktop and headless.
use super::*;
use std::fs::{self, File};
use std::sync::Mutex;
use uuid::Uuid;

#[cfg(target_os = "macos")]
mod macos;

const CURRENT: &str = "current";
const INLINE: &[u8] = b"Molt2\n";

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

// Only the short-lived bearer is reusable. Never cache the account or its
// refresh token. All lookups and changes run under the same process/file lock.
pub(super) struct Cached {
    revision: Uuid,
    access: Zeroizing<String>,
    expires: u64,
}
type Cache = Mutex<Option<Cached>>;

pub(super) trait Vault {
    // macOS publishes one revisioned item. Other vaults use chunked
    // generations and must not reuse a bearer without a revision check.
    fn single_item_cache(&self) -> Option<&Cache> {
        None
    }
    fn revision(&self) -> Result<Option<Uuid>, String> {
        Ok(None)
    }
    fn get(&self, name: &str) -> Result<Option<Zeroizing<Vec<u8>>>, String>;
    fn put(&self, name: &str, value: &[u8]) -> Result<(), String>;
    fn delete(&self, name: &str) -> Result<(), String>;
}
pub(super) struct System;
#[cfg(not(target_os = "macos"))]
fn entry(name: &str) -> Result<keyring::Entry, String> {
    if cfg!(test) {
        return Err(FAILED.into());
    }
    keyring::Entry::new(SERVICE, name).map_err(|_| FAILED.into())
}
#[cfg(not(target_os = "macos"))]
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

pub(super) fn cached(v: &impl Vault) -> Result<Option<Zeroizing<String>>, String> {
    let Some(cache) = v.single_item_cache() else {
        return Ok(None);
    };
    let mut slot = cache.lock().map_err(|_| FAILED)?;
    let Some(entry) = slot.take() else {
        return Ok(None);
    };
    if entry.expires <= crate::now() + REFRESH_MARGIN || v.revision()? != Some(entry.revision) {
        return Ok(None);
    }
    let access = entry.access.clone();
    *slot = Some(entry);
    Ok(Some(access))
}

pub(super) fn remember(v: &impl Vault, a: &Account) {
    let Some(cache) = v.single_item_cache() else {
        return;
    };
    let Some(t) = a.registration.as_ref().and_then(|r| r.tokens.as_ref()) else {
        return;
    };
    // If no revision is available, keep using the OS store, not stale data.
    if t.expires > crate::now() + REFRESH_MARGIN
        && let Ok(Some(revision)) = v.revision()
        && let Ok(mut slot) = cache.lock()
    {
        *slot = Some(Cached {
            revision,
            expires: t.expires,
            access: Zeroizing::new(t.access.clone()),
        });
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
fn generation(raw: &[u8]) -> Result<Generation, String> {
    let g: Generation = serde_json::from_slice(raw).map_err(|_| FAILED)?;
    if !(1..=MAX).contains(&g.size) {
        return Err(FAILED.into());
    }
    Ok(g)
}
pub(super) fn load(v: &impl Vault, stop: &AtomicBool) -> Result<Option<Account>, String> {
    check(stop)?;
    let Some(raw) = v.get(CURRENT)? else {
        return Ok(None);
    };
    check(stop)?;
    if v.single_item_cache().is_some()
        && let Some(bytes) = raw.strip_prefix(INLINE)
    {
        let mut lines = bytes.splitn(2, |b| *b == b'\n');
        let account = decode(lines.next().ok_or(FAILED)?)?;
        // The first migrated record retains only the old part names for
        // idempotent cleanup after an interruption, until the next save.
        if let Some(old) = lines.next() {
            generation(old)?.clear(v)?;
        }
        return Ok(Some(account));
    }
    let g = generation(&raw)?;
    let mut bytes = Zeroizing::new(Vec::with_capacity(g.size));
    for i in 0..g.size.div_ceil(CHUNK) {
        let part = v.get(&g.name(i))?.ok_or(FAILED)?;
        check(stop)?;
        if part.len() != CHUNK.min(g.size - bytes.len()) {
            return Err(FAILED.into());
        }
        bytes.extend_from_slice(&part);
    }
    let account = decode(&bytes)?;
    if v.single_item_cache().is_some() {
        // Publish in place only after validating the complete legacy account.
        // Older readers cannot resurrect the old grant from a second pointer.
        publish(v, &account, Some(&g))?;
        g.clear(v)?;
    }
    Ok(Some(account))
}
fn decode(bytes: &[u8]) -> Result<Account, String> {
    if bytes.len() > MAX {
        return Err(FAILED.into());
    }
    let account: Account = serde_json::from_slice(bytes).map_err(|_| FAILED)?;
    if account.host.is_nil()
        || account.registration.as_ref().is_some_and(|r| {
            !valid_client(&r.client_id)
                || r.subject.is_empty()
                || r.tokens.as_ref().is_some_and(|t| !t.valid())
        })
    {
        return Err(FAILED.into());
    }
    Ok(account)
}
pub(super) fn save(v: &impl Vault, a: &Account) -> Result<(), String> {
    publish(v, a, None)
}
fn publish(v: &impl Vault, a: &Account, cleanup: Option<&Generation>) -> Result<(), String> {
    let prefix = if v.single_item_cache().is_some() {
        INLINE
    } else {
        &[]
    };
    let mut bytes = Zeroizing::new(prefix.to_vec());
    serde_json::to_writer(&mut *bytes, a).map_err(|_| FAILED)?;
    if bytes.len() - prefix.len() > MAX {
        return Err(FAILED.into());
    }
    if let Some(cache) = v.single_item_cache() {
        if let Some(old) = cleanup {
            bytes.push(b'\n');
            serde_json::to_writer(&mut *bytes, old).map_err(|_| FAILED)?;
        }
        *cache.lock().map_err(|_| FAILED)? = None;
        return v.put(CURRENT, &bytes);
    }
    let previous = v.get(CURRENT)?.map(|raw| generation(&raw)).transpose()?;
    let next = Generation {
        id: Uuid::new_v4(),
        size: bytes.len(),
    };
    let commit = || {
        for (i, part) in bytes.chunks(CHUNK).enumerate() {
            v.put(&next.name(i), part)?;
        }
        v.put(CURRENT, &serde_json::to_vec(&next).map_err(|_| FAILED)?)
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
