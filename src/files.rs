//! Host-side answers to exact read requests. Never evaluate a command string.
mod git;
mod plan;
mod private;
pub use private::{LIST, Private, entry as private_entry};
use std::{
    fs,
    io::Read,
    path::{Component, Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

pub(crate) const LIMIT: usize = 32 * 1024;
const PLAN_SOURCE_LIMIT: usize = 1024 * 1024;
const ENTRIES: usize = 1000;
const TRUNCATED: &str = "\n[output truncated]";

// Check the root itself: a linked worktree has a .git file, and a subfolder
// cannot be checkpointed against its parent's index. Never interpret a Git
// error, inaccessible marker or moved directory as an unprotected folder.
pub fn plain_folder(root: &Path) -> bool {
    root.canonicalize().as_deref().ok() == Some(root)
        && root.is_dir()
        && matches!(root.join(".git").symlink_metadata(), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
}

#[derive(Debug)]
pub enum Inspect {
    Directory,
    List(PathBuf),
    Read(PathBuf),
    Lines(PathBuf, Lines),
    Search(String, bool, PathBuf),
    Find(PathBuf, Option<String>),
    Git(git::Query),
}

#[derive(Debug)]
pub enum Lines {
    Range(usize, usize),
    Last(usize),
}

fn number(s: &str) -> Option<usize> {
    if s.starts_with('0') || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse::<u32>().ok().map(|n| n as usize)
}

// One source for native listings, reads, searches and Git path exclusions.
// Patterns have at most one leading/trailing wildcard; no path separators.
const SENSITIVE: &[&str] = &[
    "*.env*",
    "id_*",
    "*.pem",
    "*.key",
    "*.p12",
    "*.pfx",
    "*.keystore",
    "*.der",
    "*.jks",
    "*credential*",
    "*secret*",
    "*password*",
    "*passwd*",
    "*token*",
    "*private_key*",
    "*private-key*",
    "*privatekey*",
    "*api_key*",
    "*api-key*",
    "*apikey*",
    "*service_account*",
    "*service-account*",
    "*serviceaccount*",
];
/// Exclude common credential names from unattended reads and local checkpoints.
pub fn sensitive_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    SENSITIVE.iter().any(|pattern| {
        let word = pattern.trim_matches('*');
        match (pattern.starts_with('*'), pattern.ends_with('*')) {
            (true, true) => lower.contains(word),
            (true, false) => lower.ends_with(word),
            (false, true) => lower.starts_with(word),
            (false, false) => lower == word,
        }
    })
}

// Check the full source before selecting lines. Never return the marker or
// surrounding content as part of an error. This is not a secret scanner.
pub fn private_key_marker(text: &str) -> bool {
    text.lines().any(|line| {
        line.split_once("-----BEGIN ")
            .is_some_and(|(_, rest)| rest.contains("PRIVATE KEY-----"))
    })
}
fn shareable(text: String) -> Result<String, String> {
    if private_key_marker(&text) {
        return Err("Automatic sharing withheld: private key marker.".into());
    }
    Ok(text)
}

/// What a listing may show of a folder: no hidden, sensitive or private names.
pub(crate) fn shown(
    mut entries: Vec<(String, bool)>,
    folder: &Path,
    private: &Private,
) -> Vec<(String, bool)> {
    entries.retain(|(name, _)| {
        !name.starts_with('.') && !sensitive_name(name) && !private.covers(&folder.join(name))
    });
    entries
}

pub(crate) fn component(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with(['.', '-'])
        && !s.ends_with('.')
        && !sensitive_name(s)
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
}

fn text_name(name: &str) -> bool {
    if matches!(
        name,
        ".gitignore" | ".editorconfig" | "Makefile" | "Dockerfile" | "README" | "LICENSE"
    ) {
        return true;
    }
    component(name)
        && matches!(
            name.rsplit_once('.').map(|(_, ext)| ext),
            Some(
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
                    | "toml"
                    | "json"
                    | "yaml"
                    | "yml"
                    | "txt"
                    | "sh"
                    | "sql"
                    | "lock"
                    | "ini"
                    | "cfg"
                    | "xml"
            )
        )
}

fn path(name: &str, file: bool) -> Option<PathBuf> {
    let mut parts = name.rsplit('/');
    let last = parts.next()?;
    let valid = if file {
        text_name(last)
    } else {
        component(last)
    };
    // Use the same native separators as paths discovered during directory traversal.
    (valid && parts.all(component)).then(|| name.split('/').collect())
}

pub(crate) fn build_dir(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "build"
            | "target"
            | "dist"
            | "node_modules"
            | "vendor"
            | "__pycache__"
            | "out"
            | "coverage"
    )
}

// Quoted search text is one literal, never evaluated or concatenated.
fn literal_target(args: &str, double_quotes: bool) -> Option<(&str, Option<&str>)> {
    let (literal, target) = if args.starts_with('\'') || (double_quotes && args.starts_with('"')) {
        let (literal, tail) = args[1..].split_once(&args[..1])?;
        if literal.chars().any(char::is_control)
            || (args.starts_with('"') && literal.contains(['$', '`', '\\']))
        {
            return None;
        }
        (
            literal,
            if tail.is_empty() {
                None
            } else {
                Some(tail.strip_prefix(' ')?)
            },
        )
    } else {
        let mut parts = args.splitn(2, ' ');
        let literal = parts.next()?;
        if !literal
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.:/-".contains(&b))
        {
            return None;
        }
        (literal, parts.next())
    };
    (!literal.is_empty() && !literal.starts_with('-')).then_some((literal, target))
}

fn search(args: &str) -> Option<Inspect> {
    let (ignore, args) = args
        .strip_prefix("-i ")
        .map_or((false, args), |s| (true, s));
    let (literal, scope) = literal_target(args, false)?;
    let scope = match scope {
        None => PathBuf::new(),
        Some(s) if !s.split('/').any(build_dir) => path(s, false).or_else(|| path(s, true))?,
        _ => return None,
    };
    Some(Inspect::Search(literal.into(), ignore, scope))
}

impl Inspect {
    pub fn parse(script: &str) -> Option<Self> {
        if let Some(args) = script.strip_prefix("grep -rn ") {
            return search(args);
        }
        let words = script.split(' ').collect::<Vec<_>>();
        Some(match words.as_slice() {
            ["pwd"] => Self::Directory,
            ["ls"] => Self::List(PathBuf::new()),
            ["ls", name] => Self::List(path(name, false)?),
            ["cat", name] => Self::Read(path(name, true)?),
            ["head", "-n", n, name] => Self::Lines(path(name, true)?, Lines::Range(1, number(n)?)),
            ["tail", "-n", n, name] => Self::Lines(path(name, true)?, Lines::Last(number(n)?)),
            ["sed", "-n", expr, name] => {
                let (a, b) = expr
                    .strip_prefix('\'')?
                    .strip_suffix("p'")?
                    .split_once(',')?;
                let (a, b) = (number(a)?, number(b)?);
                if a > b {
                    return None;
                }
                Self::Lines(path(name, true)?, Lines::Range(a, b))
            }
            ["git", args @ ..] => Self::Git(git::Query::parse(args)?),
            _ => return None,
        })
    }
    pub fn run(self, root: &Path) -> Result<String, String> {
        self.run_until(root, &AtomicBool::new(false), false)
    }
    pub(crate) fn run_until(
        self,
        root: &Path,
        stop: &AtomicBool,
        plan: bool,
    ) -> Result<String, String> {
        let source_limit = if plan { PLAN_SOURCE_LIMIT } else { LIMIT };
        let private = match self {
            Self::Directory => Private::default(),
            _ => Private::load(root)?,
        };
        // Answer before looking, and as a result, so the turn can go on without it.
        if self.path().is_some_and(|path| private.covers(path)) {
            return Ok(private::WITHHELD.into());
        }
        let mut output = match self {
            Self::Directory => root.display().to_string(),
            Self::List(path) => shown(list(root, &path)?, &path, &private)
                .into_iter()
                .map(|(n, dir)| if dir { format!("{n}/") } else { n })
                .collect::<Vec<_>>()
                .join("\n"),
            Self::Read(path) => shareable(read(root, &path, LIMIT)?)?,
            Self::Lines(path, selection) => {
                let text = shareable(read(root, &path, source_limit)?)?;
                let lines = text.split_inclusive('\n');
                match selection {
                    Lines::Range(a, b) => lines.take(b).skip(a.saturating_sub(1)).collect(),
                    Lines::Last(n) => lines
                        .clone()
                        .skip(lines.count().saturating_sub(n))
                        .collect(),
                }
            }
            Self::Search(needle, ignore, path) => {
                let needle = if ignore {
                    needle.to_lowercase()
                } else {
                    needle
                };
                walk(
                    root,
                    path,
                    Query::Text {
                        needle,
                        ignore,
                        source_limit,
                    },
                    &private,
                    stop,
                )?
            }
            Self::Find(path, glob) => walk(root, path, Query::Files(glob), &private, stop)?,
            Self::Git(query) => shareable(query.run(root, &private, stop)?)?,
        };
        if output.len() > LIMIT {
            output.truncate(output.floor_char_boundary(LIMIT - TRUNCATED.len()));
            output.push_str(TRUNCATED);
        }
        Ok(output)
    }
    fn path(&self) -> Option<&Path> {
        match self {
            Self::List(path)
            | Self::Read(path)
            | Self::Lines(path, _)
            | Self::Search(_, _, path)
            | Self::Find(path, _) => Some(path),
            Self::Directory | Self::Git(_) => None,
        }
    }
}

enum Query {
    Text {
        needle: String,
        ignore: bool,
        source_limit: usize,
    },
    Files(Option<String>),
}

fn walk(
    root: &Path,
    start: PathBuf,
    query: Query,
    private: &Private,
    stop: &AtomicBool,
) -> Result<String, String> {
    // Larger Plan sources must not multiply the aggregate scan budget.
    let mut bytes_left = LIMIT * ENTRIES;
    let mut todo = vec![start];
    let mut output = String::new();
    let mut matches = 0;
    let mut remaining = ENTRIES;
    while let Some(path) = todo.pop() {
        if stop.load(Ordering::Relaxed) {
            return Err("Stopped".into());
        }
        let full = checked(root, &path)?;
        if full.is_dir() {
            if path
                .file_name()
                .is_some_and(|n| n.as_encoded_bytes().starts_with(b"."))
            {
                return Err("Hidden folder".into());
            }
            let entries = list(root, &path)?;
            remaining = remaining
                .checked_sub(entries.len())
                .ok_or("Search exceeds 1,000 entries. Choose a subfolder.")?;
            for (name, dir) in entries.into_iter().rev() {
                let eligible = if dir {
                    component(&name) && !build_dir(&name)
                } else {
                    text_name(&name)
                };
                let path = path.join(name);
                if eligible && !private.covers(&path) {
                    todo.push(path);
                }
            }
            continue;
        }
        if !path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(text_name)
        {
            return Err("Unsupported search target".into());
        }
        let mut append = |row: String| {
            if matches == 500 || output.len() + row.len() > LIMIT - TRUNCATED.len() {
                output.push_str(TRUNCATED);
                return false;
            }
            output.push_str(&row);
            matches += 1;
            true
        };
        match &query {
            Query::Files(glob) => {
                let name = path.file_name().unwrap().to_string_lossy();
                let matched = glob.as_ref().is_none_or(|g| match g.split_once('*') {
                    Some((prefix, suffix)) => name
                        .strip_prefix(prefix)
                        .is_some_and(|rest| rest.ends_with(suffix)),
                    None => name == *g,
                });
                if matched && !append(format!("{}\n", path.display())) {
                    break;
                }
            }
            Query::Text {
                needle,
                ignore,
                source_limit,
            } => {
                let size = full.metadata().map_err(|e| e.to_string())?.len();
                if size > *source_limit as u64 {
                    continue;
                }
                let Some(left) = bytes_left.checked_sub(size as usize) else {
                    output.push_str(TRUNCATED);
                    break;
                };
                bytes_left = left;
                let Ok(text) = read(root, &path, size as usize).and_then(shareable) else {
                    continue;
                };
                for (i, line) in text.lines().enumerate() {
                    let found = if *ignore {
                        line.to_lowercase().contains(needle)
                    } else {
                        line.contains(needle)
                    };
                    if found && !append(format!("{}:{}:{}\n", path.display(), i + 1, line)) {
                        return Ok(output);
                    }
                }
            }
        }
    }
    Ok(output)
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
fn access_error(error: std::io::Error) -> String {
    match error.kind() {
        std::io::ErrorKind::NotFound => {
            "Path not found in this project. It may have moved or never been created.".into()
        }
        std::io::ErrorKind::PermissionDenied => {
            "Cannot open this project path. Check file permissions.".into()
        }
        _ => error.to_string(),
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
        let meta = fs::symlink_metadata(&full).map_err(access_error)?;
        if linked(&meta) || !(meta.is_dir() || meta.is_file()) {
            return Err("Only regular project files and directories are supported.".into());
        }
    }
    if !full.canonicalize().map_err(access_error)?.starts_with(root) {
        return Err("Outside this project".into());
    }
    Ok(full)
}
// Anchor every lookup at the previous open directory, not a reconstructed
// absolute path. A parent swapped for a link after validation cannot redirect us.
#[cfg(unix)]
fn open_checked(root: &Path, path: &Path) -> Result<fs::File, String> {
    use rustix::fs::{Mode, OFlags, open, openat};
    let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
    let mut fd =
        open(root, flags | OFlags::DIRECTORY, Mode::empty()).map_err(|e| access_error(e.into()))?;
    for part in path.components() {
        let Component::Normal(name) = part else {
            return Err("Not a project path".into());
        };
        fd = openat(&fd, name, flags, Mode::empty()).map_err(|e| access_error(e.into()))?;
    }
    Ok(fd.into())
}

pub fn list(root: &Path, path: &Path) -> Result<Vec<(String, bool)>, String> {
    const TOO_MANY: &str = "Folder has more than 1,000 entries. Open a subfolder instead.";
    let mut entries = Vec::new();
    #[cfg(unix)]
    {
        use rustix::fs::{Dir, FileType};
        checked(root, path)?;
        let dir = Dir::new(open_checked(root, path)?).map_err(|e| e.to_string())?;
        let mut count = 0;
        for item in dir {
            let item = item.map_err(|e| e.to_string())?;
            let name = item.file_name().to_bytes();
            if matches!(name, b"." | b"..") {
                continue;
            }
            count += 1;
            if count > ENTRIES {
                return Err(TOO_MANY.into());
            }
            let Ok(name) = std::str::from_utf8(name) else {
                continue;
            };
            let kind = item.file_type();
            if name != ".git" && matches!(kind, FileType::Directory | FileType::RegularFile) {
                entries.push((name.to_string(), kind == FileType::Directory));
            }
        }
    }
    #[cfg(windows)]
    for (i, item) in fs::read_dir(checked(root, path)?)
        .map_err(|e| e.to_string())?
        .enumerate()
    {
        if i == ENTRIES {
            return Err(TOO_MANY.into());
        }
        let item = item.map_err(|e| e.to_string())?;
        let Ok(name) = item.file_name().into_string() else {
            continue;
        };
        let meta = item.metadata().map_err(|e| e.to_string())?;
        if name != ".git" && !linked(&meta) && (meta.is_dir() || meta.is_file()) {
            entries.push((name, meta.is_dir()));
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
    #[cfg(unix)]
    let file = open_checked(root, path)?;
    #[cfg(windows)]
    let file = {
        use std::os::windows::fs::OpenOptionsExt;
        fs::OpenOptions::new()
            .read(true)
            .custom_flags(0x00200000) // FILE_FLAG_OPEN_REPARSE_POINT
            .open(full)
            .map_err(access_error)?
    };
    let meta = file.metadata().map_err(|e| e.to_string())?;
    if linked(&meta) || !meta.is_file() {
        return Err("Not a regular file".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.nlink() != 1 {
            return Err("Linked file".into());
        }
    }
    file.take(limit as u64 + 1)
        .read_to_string(&mut text)
        .map_err(|_| "Cannot read as UTF-8 text")?;
    if text.len() > limit || text.contains('\0') {
        return Err(format!("Text files only, up to {} KiB", limit / 1024));
    }
    Ok(text)
}
/// The project's own AGENTS.md, under the rules of a native read. Only the file at
/// the root counts, and `None` means there is none. The caller cuts a long one, so
/// the whole source is checked for a private key first.
pub(crate) fn instructions(root: &Path) -> Option<Result<String, String>> {
    let name = Path::new("AGENTS.md");
    match fs::symlink_metadata(root.join(name)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => Some(Err(access_error(e))),
        Ok(meta) if linked(&meta) => Some(Err(
            "It is a link, and Molt reads regular files only.".into()
        )),
        Ok(_) => Some(Private::load(root).and_then(|private| {
            if private.covers(name) {
                return Err(format!("It is marked private in {LIST}."));
            }
            read(root, name, PLAN_SOURCE_LIMIT).and_then(shareable)
        })),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_missing_git_marker_in_an_existing_folder_is_plain() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        assert!(plain_folder(&root));
        assert!(!plain_folder(&root.join("missing")));
        let marker = root.join(".git");
        fs::write(&marker, "gitdir: missing").unwrap();
        assert!(!plain_folder(&root));
        fs::remove_file(&marker).unwrap();
        fs::create_dir(&marker).unwrap();
        assert!(!plain_folder(&root));
    }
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
