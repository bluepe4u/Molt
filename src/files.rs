//! Read-only workspace access. No shell parsing or symlink traversal.
use std::{
    fs,
    io::Read,
    path::{Component, Path, PathBuf},
};

#[derive(Debug)]
pub enum Inspect {
    Directory,
    List(PathBuf),
    Read(PathBuf),
}
impl Inspect {
    pub fn parse(script: &str) -> Option<Self> {
        match script {
            "pwd" => return Some(Self::Directory),
            "ls" => return Some(Self::List(PathBuf::new())),
            _ => (),
        }
        let (op, name) = script.split_once(' ')?;
        if name.is_empty()
            || !name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"_./-".contains(&c))
            || name
                .split('/')
                .any(|s| s.is_empty() || s.starts_with(['.', '-']))
        {
            return None;
        }
        let path = PathBuf::from(name);
        match op {
            "ls" => Some(Self::List(path)),
            "cat"
                if matches!(
                    path.extension()?.to_str()?,
                    "rs" | "py"
                        | "js"
                        | "jsx"
                        | "ts"
                        | "tsx"
                        | "css"
                        | "html"
                        | "go"
                        | "java"
                        | "c"
                        | "cpp"
                        | "h"
                        | "md"
                        | "rb"
                        | "swift"
                ) =>
            {
                Some(Self::Read(path))
            }
            _ => None,
        }
    }
    pub fn run(self, root: &Path) -> Result<String, String> {
        match self {
            Self::Directory => Ok(root.display().to_string()),
            Self::List(path) => Ok(list(root, &path)?
                .into_iter()
                .filter(|(n, _)| !n.starts_with('.'))
                .map(|(n, dir)| if dir { format!("{n}/") } else { n })
                .collect::<Vec<_>>()
                .join("\n")),
            Self::Read(path) => read(root, &path, 32768),
        }
    }
}
fn checked(root: &Path, path: &Path) -> Result<PathBuf, String> {
    if root.canonicalize().as_deref().ok() != Some(root) {
        return Err("Project moved or unavailable. Reopen it first.".into());
    }
    let mut full = root.to_path_buf();
    for component in path.components() {
        let Component::Normal(name) = component else {
            return Err("Not a project path".into());
        };
        full.push(name);
        let meta = fs::symlink_metadata(&full).map_err(|e| e.to_string())?;
        if meta.is_symlink() || !(meta.is_dir() || meta.is_file()) {
            return Err("Only regular project files and directories are supported.".into());
        }
    }
    if !full
        .canonicalize()
        .map_err(|e| e.to_string())?
        .starts_with(root)
    {
        return Err("Outside this project".into());
    }
    Ok(full)
}
pub fn list(root: &Path, path: &Path) -> Result<Vec<(String, bool)>, String> {
    let mut entries = Vec::new();
    for item in fs::read_dir(checked(root, path)?).map_err(|e| e.to_string())? {
        let item = item.map_err(|e| e.to_string())?;
        let Ok(name) = item.file_name().into_string() else {
            continue;
        };
        let kind = item.file_type().map_err(|e| e.to_string())?;
        if name == ".git" || (!kind.is_dir() && !kind.is_file()) {
            continue;
        }
        entries.push((name, kind.is_dir()));
        if entries.len() > 1000 {
            return Err("Folder has more than 1,000 entries. Open a subfolder instead.".into());
        }
    }
    entries.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    Ok(entries)
}
pub fn read(root: &Path, path: &Path, limit: usize) -> Result<String, String> {
    let full = checked(root, path)?;
    if !full.is_file() {
        return Err("Not a regular file".into());
    }
    let mut text = String::new();
    fs::File::open(full)
        .map_err(|e| e.to_string())?
        .take(limit as u64 + 1)
        .read_to_string(&mut text)
        .map_err(|_| "Cannot read as UTF-8 text")?;
    if text.len() > limit || text.contains('\0') {
        return Err(format!("Text files only, up to {} KiB", limit / 1024));
    }
    Ok(text)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn read_scope() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        fs::write(root.join("lib.rs"), "sample").unwrap();
        assert_eq!(
            Inspect::parse("cat lib.rs").unwrap().run(&root).unwrap(),
            "sample"
        );
        for s in [
            "ls ..",
            "ls /",
            "ls && pwd",
            "cat .env",
            "cat a/../../file.rs",
            "cat $(pwd).rs",
            "cat .hidden/main.rs",
            "ls\nwhoami",
            "cat lib.rs > file",
        ] {
            assert!(Inspect::parse(s).is_none(), "{s}")
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(root.join("lib.rs"), root.join("link.rs")).unwrap();
            assert!(read(&root, Path::new("link.rs"), 500).is_err());
        }
    }
}
