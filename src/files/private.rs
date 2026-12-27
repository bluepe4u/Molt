//! Paths the person marked private in the project's `.moltignore`.
//!
//! Molt's own reads, search, Git reads and checkpoints leave them out. The list
//! can only withhold, never share. `process::confine` keeps commands out of them.
use super::{LIMIT, read};
use icu_normalizer::ComposingNormalizerBorrowed;
use std::{
    collections::HashSet,
    io::ErrorKind,
    path::{Component, Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

pub const LIST: &str = ".moltignore";
/// What the model gets instead of a private path. The same for a missing file,
/// so it does not say what is there.
pub(super) const WITHHELD: &str = "Not shared: the person marked this path private. Do not open it another way. If the task needs it, ask them.";
// Git takes every rule on its command line, which Windows caps at 32,767 characters.
const BYTES: usize = 8 * 1024;
const RULES: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Part {
    /// `**`: any number of folders.
    Any,
    Name(Vec<Glyph>),
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Glyph {
    Star,
    Char(char),
}
#[derive(Debug, Clone)]
pub struct Rule {
    pub line: usize,
    /// The line as written, without surrounding spaces.
    pub text: String,
    /// From the main checkout of a linked worktree, not from this folder.
    pub main: bool,
    parts: Vec<Part>,
    folded: Vec<Part>,
}
#[derive(Debug, Clone, Default)]
pub struct Private(Vec<Rule>);
/// A rule and how far down a path it has matched.
type Progress<'a> = (&'a Rule, Vec<bool>);

fn nfc(s: &str) -> String {
    ComposingNormalizerBorrowed::new_nfc()
        .normalize(s)
        .into_owned()
}
// macOS and Windows open a file under another case or Unicode form of its name.
// Compare one form everywhere: withholding one file too many is the safe mistake.
// Letter by letter, since Σ otherwise depends on whether it ends the text.
fn fold(s: &str) -> String {
    let s = nfc(s);
    let lower = s.chars().flat_map(char::to_lowercase);
    nfc(&lower
        .map(|c| if c == 'ς' { 'σ' } else { c })
        .collect::<String>())
}
fn fold_name(name: &[Glyph]) -> Vec<Glyph> {
    let mut out = Vec::new();
    for run in name.split_inclusive(|g| *g == Glyph::Star) {
        let (text, star) = match run.split_last() {
            Some((Glyph::Star, text)) => (text, true),
            _ => (run, false),
        };
        out.extend(fold(&spell(text, false)).chars().map(Glyph::Char));
        out.extend(star.then_some(Glyph::Star));
    }
    out
}
fn spell(name: &[Glyph], git: bool) -> String {
    let mut out = String::new();
    for glyph in name {
        match glyph {
            Glyph::Star => out.push('*'),
            // Git on Windows reads a backslash as a slash, but takes [*] for a star.
            Glyph::Char(c @ ('*' | '?' | '[')) if git => out.extend(['[', *c, ']']),
            Glyph::Char('\\') if git => out.push_str("\\\\"),
            Glyph::Char(c) => out.push(*c),
        }
    }
    out
}
fn matches(name: &[Glyph], text: &[char]) -> bool {
    let (mut n, mut t, mut back) = (0, 0, None);
    while t < text.len() {
        match name.get(n) {
            Some(Glyph::Star) => {
                back = Some((n + 1, t));
                n += 1;
            }
            Some(Glyph::Char(c)) if *c == text[t] => {
                n += 1;
                t += 1;
            }
            _ => {
                let Some((star, from)) = back else {
                    return false;
                };
                back = Some((star, from + 1));
                (n, t) = (star, from + 1);
            }
        }
    }
    name[n..].iter().all(|g| *g == Glyph::Star)
}

impl Rule {
    /// `None` for a blank line or a comment. An error says what to change and
    /// never repeats the line, because a failed read can be shown to the model.
    fn parse(line: usize, raw: &str) -> Result<Option<Self>, String> {
        let bad = |why: &str| Err(format!("{LIST}, line {line}: {why}"));
        let mut text = raw.trim();
        // A backslash keeps the space after it, as in .gitignore.
        let slashes = text.len() - text.trim_end_matches('\\').len();
        let rest = &raw.trim_start()[text.len()..];
        if let Some(space) = rest.chars().next().filter(|_| slashes % 2 == 1) {
            text = &raw.trim_start()[..text.len() + space.len_utf8()];
        }
        if text.is_empty() || text.starts_with('#') {
            return Ok(None);
        }
        if text.starts_with('!') {
            return bad("exceptions with ! are not supported. Name only what is private.");
        }
        let mut names = vec![Vec::new()];
        let mut chars = text.chars();
        while let Some(c) = chars.next() {
            let glyph = match c {
                '/' => {
                    names.push(Vec::new());
                    continue;
                }
                '*' => Glyph::Star,
                '\\' => match chars.next() {
                    Some(c) if " #!*?[]{}\\".contains(c) => Glyph::Char(c),
                    _ => return bad("use / between folders, not \\."),
                },
                '?' | '[' | '{' => {
                    return bad("only * works as a wildcard. Put \\ before ?, [ or { in a name.");
                }
                c if c.is_control() => return bad("remove the control character."),
                c => Glyph::Char(c),
            };
            names.last_mut().unwrap().push(glyph);
        }
        // Like .gitignore, a slash before the end ties a rule to the project folder.
        let last = names.len() - 1;
        if last > 0 && names[last].is_empty() {
            names.pop();
        }
        let rooted = names.len() > 1;
        if rooted && names[0].is_empty() {
            names.remove(0);
        }
        if names.iter().any(|n| {
            matches!(
                n[..],
                [] | [Glyph::Char('.')] | [Glyph::Char('.'), Glyph::Char('.')]
            )
        }) {
            return bad("write a path from the project folder, without empty, . or .. parts.");
        }
        let mut parts = Vec::new();
        if !rooted {
            parts.push(Part::Any);
        }
        for mut name in names {
            let any = name.len() > 1 && name.iter().all(|g| *g == Glyph::Star);
            name.dedup_by(|a, b| *a == Glyph::Star && a == b);
            let part = if any { Part::Any } else { Part::Name(name) };
            if part != Part::Any || parts.last() != Some(&part) {
                parts.push(part);
            }
        }
        // A match covers everything inside it, so `plans/**` is `plans`.
        if parts.len() > 1 && parts.last() == Some(&Part::Any) {
            parts.pop();
        }
        let folded = parts
            .iter()
            .map(|p| match p {
                Part::Any => Part::Any,
                Part::Name(name) => Part::Name(fold_name(name)),
            })
            .collect();
        Ok(Some(Self {
            line,
            text: text.into(),
            main: false,
            parts,
            folded,
        }))
    }
    // Step through every way to match at once: a repository supplies these rules,
    // and backtracking over several `**` could take forever.
    fn start(&self) -> Vec<bool> {
        let mut at = vec![false; self.folded.len() + 1];
        at[0] = true;
        self.settle(&mut at);
        at
    }
    fn settle(&self, at: &mut [bool]) {
        for (i, part) in self.folded.iter().enumerate() {
            if at[i] && *part == Part::Any {
                at[i + 1] = true;
            }
        }
    }
    /// One folder deeper. The rule covers the path once the last flag is set.
    fn step(&self, at: &[bool], name: &[char]) -> Vec<bool> {
        let mut next = vec![false; at.len()];
        for (i, part) in self.folded.iter().enumerate().filter(|(i, _)| at[*i]) {
            match part {
                Part::Any => next[i] = true,
                Part::Name(rule) => next[i + 1] |= matches(rule, name),
            }
        }
        self.settle(&mut next);
        next
    }
    /// What is left of a match once a link is followed. A rule for every folder
    /// means every folder of the project, so only a rule that names the way to the
    /// link goes on behind it.
    fn follow(&self, mut at: Vec<bool>) -> Vec<bool> {
        if self.folded.first() == Some(&Part::Any) {
            at[..2].fill(false);
        }
        at
    }
    fn covers(&self, path: &[Vec<char>]) -> bool {
        let mut at = self.start();
        path.iter().any(|name| {
            at = self.step(&at, name);
            at[self.folded.len()]
        })
    }
    /// The same rule for Git, whose `icase` covers ASCII only.
    fn pathspecs(&self) -> [String; 2] {
        let path = self
            .parts
            .iter()
            .map(|p| match p {
                Part::Any => "**".into(),
                Part::Name(name) => spell(name, true),
            })
            .collect::<Vec<_>>()
            .join("/");
        [path.clone(), path + "/**"].map(|p| format!(":(exclude,glob,icase){p}"))
    }
}

const UNUSUAL: &str = "This name can’t be listed. Rename it, or mark its folder instead.";
/// The line for one path, tied to the project folder.
pub fn entry(path: &Path, folder: bool) -> Result<String, String> {
    exact(path, folder).map(|rule| rule.text)
}
fn exact(path: &Path, folder: bool) -> Result<Rule, String> {
    let mut line = String::new();
    for part in path.components() {
        let Component::Normal(name) = part else {
            return Err(UNUSUAL.into());
        };
        line.push('/');
        for c in name.to_str().ok_or(UNUSUAL)?.chars() {
            if "*?[{\\".contains(c) {
                line.push('\\');
            }
            line.push(c);
        }
    }
    if folder {
        line.push('/');
    } else if line.ends_with(' ') {
        line.insert(line.len() - 1, '\\');
    }
    // Some names do not survive as a line, such as one that ends in a wide space.
    Rule::parse(1, &line)
        .ok()
        .flatten()
        .filter(|rule| rule.text == line && rule.covers(&names(path)))
        .ok_or_else(|| UNUSUAL.into())
}
fn names(path: &Path) -> Vec<Vec<char>> {
    path.components()
        .filter_map(|part| match part {
            Component::Normal(name) => Some(fold(&name.to_string_lossy()).chars().collect()),
            _ => None,
        })
        .collect()
}
fn parse(text: &str) -> Result<Vec<Rule>, String> {
    let mut rules = Vec::new();
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    for (i, line) in text.lines().enumerate() {
        rules.extend(Rule::parse(i + 1, line)?);
    }
    if rules.len() > RULES {
        return Err(format!(
            "{LIST} has more than {RULES} lines in use. List folders instead of single files."
        ));
    }
    Ok(rules)
}
fn own(root: &Path) -> Result<Vec<Rule>, String> {
    match root.join(LIST).symlink_metadata() {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        _ => (),
    }
    let text = read(root, Path::new(LIST), BYTES)
        .map_err(|e| format!("Cannot use {LIST}: {}.", e.trim_end_matches('.')))?;
    parse(&text)
}
/// Nobody can open such a path: it is gone, or a link to nothing or to itself.
fn nowhere(error: &std::io::Error) -> bool {
    #[cfg(unix)]
    if error.raw_os_error() == Some(libc::ELOOP) {
        return true;
    }
    matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory)
}
// A task worktree starts from a commit, so a list that was never committed is
// missing there. The checkout it came from still has it.
pub(crate) fn main_checkout(root: &Path) -> Option<PathBuf> {
    let link = read(root, Path::new(".git"), LIMIT).ok()?;
    let link = root.join(link.trim_end().strip_prefix("gitdir: ")?);
    let trees = link.parent()?;
    let git = trees.parent()?;
    if !trees.ends_with("worktrees") || !git.ends_with(".git") {
        return None;
    }
    git.canonicalize().ok()?.parent().map(Path::to_path_buf)
}

impl Private {
    /// The files the rules came from, with the one that ties a task worktree to
    /// its main checkout.
    pub(crate) fn sources(root: &Path) -> Vec<PathBuf> {
        let main = main_checkout(root);
        let link = main.as_ref().map(|_| root.join(".git"));
        std::iter::once(root.to_path_buf())
            .chain(main)
            .map(|folder| folder.join(LIST))
            .filter(|list| list.symlink_metadata().is_ok_and(|meta| meta.is_file()))
            .chain(link)
            .collect()
    }
    /// Fails closed: a list that cannot be read or understood is an error, never
    /// an empty list.
    pub fn load(root: &Path) -> Result<Self, String> {
        let mut rules = own(root)?;
        if let Some(main) = main_checkout(root).filter(|main| main != root) {
            let list = own(&main)?.into_iter();
            rules.extend(list.map(|rule| Rule { main: true, ..rule }));
        }
        Ok(Self(rules))
    }
    /// The list with a line for exactly this path added or removed. `text` is the
    /// folder's own list. Refuses any result that would not do what was asked.
    pub fn edit(text: &str, path: &Path, folder: bool, private: bool) -> Result<String, String> {
        let Rule {
            text: entry,
            folded: same,
            ..
        } = exact(path, folder)?;
        if parse(text)?.iter().any(|rule| rule.folded == same) == private {
            return Ok(text.into());
        }
        let end = if text.contains("\r\n") { "\r\n" } else { "\n" };
        let mut out = String::with_capacity(text.len() + entry.len() + 2);
        for line in text.split_inclusive('\n') {
            let rule = Rule::parse(1, line.trim_start_matches('\u{feff}'))?;
            if private || rule.is_none_or(|rule| rule.folded != same) {
                out.push_str(line);
            }
        }
        if private {
            if !out.is_empty() && !out.ends_with('\n') {
                out.push_str(end);
            }
            out.push_str(&entry);
            out.push_str(end);
        }
        if out.len() > BYTES {
            return Err(format!(
                "{LIST} is full. List folders instead of single files."
            ));
        }
        let rules = parse(&out)?;
        if rules.iter().any(|rule| rule.folded == same) != private {
            return Err(UNUSUAL.into());
        }
        Ok(out)
    }
    /// Whether this folder's own list names exactly this path.
    pub fn listed(&self, path: &Path) -> bool {
        exact(path, false)
            .is_ok_and(|entry| self.0.iter().any(|r| !r.main && r.folded == entry.folded))
    }
    /// The rule that makes this project path private, if any.
    pub fn rule(&self, path: &Path) -> Option<&Rule> {
        if self.0.is_empty() {
            return None;
        }
        let names = names(path);
        self.0.iter().find(|rule| rule.covers(&names))
    }
    pub fn covers(&self, path: &Path) -> bool {
        self.rule(path).is_some()
    }
    /// Every path the list covers right now, by the exact name the system uses. A
    /// private folder stands for everything in it, and a private link for the
    /// place it leads to. A folder that cannot be searched counts as private,
    /// because nobody can say what is in it.
    pub(crate) fn present(&self, root: &Path, stop: &AtomicBool) -> Result<Vec<PathBuf>, String> {
        let mut found = Vec::new();
        let start = self.0.iter().map(|rule| (rule, rule.start())).collect();
        let mut folders: Vec<(PathBuf, Vec<Progress>, bool)> = vec![(root.into(), start, false)];
        // Links can lead in circles. Behind one, take each step of a rule only once
        // in each folder.
        let mut taken = HashSet::new();
        while let Some((folder, mut rules, linked)) = folders.pop() {
            if stop.load(Ordering::Relaxed) {
                return Err("Stopped".into());
            }
            if linked {
                for (rule, at) in &mut rules {
                    for (i, on) in at.iter_mut().enumerate().filter(|(_, on)| **on) {
                        *on = taken.insert((folder.clone(), std::ptr::from_ref(*rule), i));
                    }
                }
                rules.retain(|(_, at)| at.contains(&true));
                if rules.is_empty() {
                    continue;
                }
            }
            let entries = match folder
                .read_dir()
                .and_then(Iterator::collect::<Result<Vec<_>, _>>)
            {
                Ok(entries) => entries,
                Err(e) if e.kind() == ErrorKind::NotFound => continue,
                Err(_) if folder != root => {
                    found.push(folder);
                    continue;
                }
                Err(e) => return Err(format!("Cannot look for private files: {e}.")),
            };
            for entry in entries {
                let name = entry.file_name();
                // Git's own store holds copies under other names. See SECURITY.md.
                if name == ".git" {
                    continue;
                }
                let name = fold(&name.to_string_lossy()).chars().collect::<Vec<_>>();
                let mut deeper = rules
                    .iter()
                    .map(|(rule, at)| (*rule, rule.step(at, &name)))
                    .filter(|(_, at)| at.contains(&true))
                    .collect::<Vec<_>>();
                let private = deeper.iter().any(|(_, at)| at.last() == Some(&true));
                let kind = entry.file_type();
                let link = kind.as_ref().is_ok_and(|kind| kind.is_symlink());
                if link && !private {
                    for (rule, at) in &mut deeper {
                        *at = rule.follow(std::mem::take(at));
                    }
                    deeper.retain(|(_, at)| at.contains(&true));
                }
                if deeper.is_empty() {
                    continue;
                }
                if !private && !link {
                    if kind.is_ok_and(|kind| kind.is_dir()) {
                        folders.push((entry.path(), deeper, linked));
                    }
                    continue;
                }
                match entry.path().canonicalize() {
                    Ok(real) if private => found.push(real),
                    Ok(real) if real.is_dir() => folders.push((real, deeper, true)),
                    Ok(_) => (),
                    Err(e) if nowhere(&e) => (),
                    Err(e) => return Err(format!("Cannot find a private file: {e}.")),
                }
            }
        }
        found.sort();
        found.dedup_by(|path, folder| path.starts_with(folder));
        Ok(found)
    }
    pub(crate) fn texts(&self) -> Vec<String> {
        self.0.iter().map(|rule| rule.text.clone()).collect()
    }
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub(super) fn pathspecs(&self) -> impl Iterator<Item = String> {
        self.0.iter().flat_map(Rule::pathspecs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn present(root: &Path, list: &str) -> Result<Vec<PathBuf>, String> {
        let found = Private(parse(list).unwrap()).present(root, &AtomicBool::new(false))?;
        let short = |path: PathBuf| {
            path.strip_prefix(root)
                .map(Path::to_path_buf)
                .unwrap_or(path)
        };
        Ok(found.into_iter().map(short).collect())
    }

    #[test]
    fn every_existing_private_path_is_named_exactly_once() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        for name in [
            "Notes.txt",
            "a/b/notes.TXT",
            "a/notes.txt.bak",
            "Plans/deep/notes.txt",
            "x/plans/open.md",
            "x/\u{41f}\u{41b}\u{410}\u{41d}.md",
            ".git/notes.txt",
            "x/.git/refs/notes.txt",
        ] {
            fs::create_dir_all(root.join(name).parent().unwrap()).unwrap();
            fs::write(root.join(name), "").unwrap();
        }
        assert_eq!(
            present(&root, "notes.txt\n/plans/\nx/*.md\n").unwrap(),
            [
                "Notes.txt",
                "Plans",
                "a/b/notes.TXT",
                "x/\u{41f}\u{41b}\u{410}\u{41d}.md"
            ]
            .map(PathBuf::from)
        );
        // The wider match replaces what is inside it. A missing name is no error.
        assert_eq!(
            present(&root, "**/b/notes.txt\na\nnone\n").unwrap(),
            [Path::new("a")]
        );
        assert!(present(&root, "").unwrap().is_empty());
        let stopped = Private(parse("a").unwrap()).present(&root, &AtomicBool::new(true));
        assert_eq!(stopped.unwrap_err(), "Stopped");
    }

    #[cfg(unix)]
    #[test]
    fn a_private_link_stands_for_its_target() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let root = base.join("project");
        fs::create_dir_all(root.join("shut/in")).unwrap();
        fs::create_dir(base.join("away")).unwrap();
        for (to, name) in [("../away", "docs"), ("missing", "gone")] {
            symlink(to, root.join(name)).unwrap();
        }
        assert_eq!(present(&root, "docs\ngone\n").unwrap(), [base.join("away")]);
        // Behind a link, only a rule that names the way there goes on. A name for
        // every folder means the project's own folders.
        for name in ["away/x/key", "away/key", "project/shut/in/key"] {
            fs::create_dir_all(base.join(name).parent().unwrap()).unwrap();
            fs::write(base.join(name), "").unwrap();
        }
        for (to, name) in [("..", "away/up"), ("self", "self"), (".", "shut/again")] {
            let at = if name == "away/up" { &base } else { &root };
            symlink(to, at.join(name)).unwrap();
        }
        let away = |names: &[&str]| names.iter().map(|n| base.join(n)).collect::<Vec<_>>();
        assert_eq!(
            present(&root, "/docs/key\nself/a\n").unwrap(),
            away(&["away/key"])
        );
        assert_eq!(
            present(&root, "docs/**/key").unwrap(),
            [
                away(&["away/key", "away/x/key"]),
                vec!["shut/in/key".into()]
            ]
            .concat()
        );
        assert_eq!(
            present(&root, "key\n**/again/*/key").unwrap(),
            [Path::new("shut/in/key")]
        );
        // Root can search every folder, so this part needs an ordinary user.
        let shut = root.join("shut");
        fs::set_permissions(&shut, fs::Permissions::from_mode(0o000)).unwrap();
        let searched = shut.read_dir().is_ok();
        let found = present(&root, "secret-name").unwrap();
        fs::set_permissions(&shut, fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(found.is_empty(), searched);
    }
}
