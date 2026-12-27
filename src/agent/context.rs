//! Export disposable context only. This is not a sandbox for a user-approved shell.
use super::Entry;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};

const INVALID: &str = "Context edit rejected: use a regular UTF-8 transcript.json with only an items array of role/text entries. Previous context retained.";
const TOO_LARGE: &str = "Context edit too large. Previous context retained.";

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Transcript {
    // A block reason is returned to the agent but not copied into editable data.
    #[serde(serialize_with = "super::save_history")]
    pub items: Vec<Entry>,
}

pub(super) struct Workspace {
    _directory: tempfile::TempDir,
    pub path: PathBuf,
    original: Vec<u8>,
    max_input: usize,
}
impl Workspace {
    pub fn create(transcript: &Transcript, max_input: usize) -> Result<Self, String> {
        let mut builder = tempfile::Builder::new();
        builder.prefix("molt-context-");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            builder.permissions(fs::Permissions::from_mode(0o700));
        }
        let directory = builder
            .tempdir()
            .map_err(|e| format!("Create context directory: {e}"))?;
        let path = directory.path().join("transcript.json");
        let original = serde_json::to_vec(transcript).map_err(|e| e.to_string())?;
        if original.len() > max_input {
            return Err(TOO_LARGE.into());
        }
        fs::File::create_new(&path)
            .and_then(|mut f| f.write_all(&original))
            .map_err(|e| format!("Write working context: {e}"))?;
        Ok(Self {
            _directory: directory,
            path,
            original,
            max_input,
        })
    }
    /// Only this command uses it, and it is removed afterwards.
    pub fn folder(&self) -> &Path {
        self._directory.path()
    }
    pub fn read_edit(&self) -> Result<Option<Transcript>, String> {
        let metadata = fs::symlink_metadata(&self.path).map_err(|_| INVALID)?;
        if !metadata.is_file() {
            return Err(INVALID.into());
        }
        if metadata.len() > self.max_input as u64 {
            return Err(TOO_LARGE.into());
        }
        let mut options = fs::OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.custom_flags(0x00200000); // FILE_FLAG_OPEN_REPARSE_POINT
        }
        let file = options.open(&self.path).map_err(|_| INVALID)?;
        let meta = file.metadata().map_err(|_| INVALID)?;
        if !meta.is_file() {
            return Err(INVALID.into());
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if meta.nlink() != 1 {
                return Err(INVALID.into());
            }
        }
        let mut bytes = Vec::new();
        file.take(self.max_input as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| INVALID)?;
        if bytes == self.original {
            return Ok(None);
        }
        if bytes.len() > self.max_input {
            return Err(TOO_LARGE.into());
        }
        // Windows PowerShell's UTF-8 writer can add a byte order mark.
        let data = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
        let edit: Transcript = serde_json::from_slice(data).map_err(|_| INVALID)?;
        Ok(Some(edit))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn private_bounded_and_disposable() {
        let view = Workspace::create(&Transcript::default(), 1024).unwrap();
        assert!(view.read_edit().unwrap().is_none());
        let path = view.path.clone();
        fs::File::create(&path).unwrap().set_len(1025).unwrap();
        assert!(view.read_edit().is_err());
        fs::write(&path, [0xff]).unwrap();
        assert!(view.read_edit().is_err());
        fs::remove_file(&path).unwrap();
        assert!(view.read_edit().is_err());
        fs::create_dir(&path).unwrap();
        assert!(view.read_edit().is_err());
        drop(view);
        assert!(!path.parent().unwrap().exists());
    }
    #[cfg(unix)]
    #[test]
    fn rejects_links_and_special_files() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let view = Workspace::create(&Transcript::default(), 1024).unwrap();
        let other = Workspace::create(&Transcript::default(), 1024).unwrap();
        assert_eq!(
            view.path
                .parent()
                .unwrap()
                .metadata()
                .unwrap()
                .permissions()
                .mode()
                & 0o077,
            0
        );
        fs::remove_file(&view.path).unwrap();
        symlink(&other.path, &view.path).unwrap();
        assert!(view.read_edit().is_err());
        fs::remove_file(&view.path).unwrap();
        fs::hard_link(&other.path, &view.path).unwrap();
        assert!(view.read_edit().is_err());
        fs::remove_file(&view.path).unwrap();
        let _socket = std::os::unix::net::UnixListener::bind(&view.path).unwrap();
        assert!(view.read_edit().is_err());
    }
}
