//! Paths the person marked private in the project's `.moltignore`.
//!
//! Molt's own reads, search, Git reads and checkpoints leave them out. The list
//! can only withhold, never share, and it does not confine a shell script.
use super::{LIMIT, read};
use icu_normalizer::ComposingNormalizerBorrowed;
use std::path::{Component, Path, PathBuf};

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
    fn covers(&self, path: &[Vec<char>]) -> bool {
        let end = self.folded.len();
        let settle = |at: &mut Vec<bool>| {
            for i in 0..end {
                if at[i] && self.folded[i] == Part::Any {
                    at[i + 1] = true;
                }
            }
        };
        let mut at = vec![false; end + 1];
        at[0] = true;
        settle(&mut at);
        path.iter().any(|name| {
            let mut next = vec![false; end + 1];
            for i in (0..end).filter(|&i| at[i]) {
                match &self.folded[i] {
                    Part::Any => next[i] = true,
                    Part::Name(rule) => next[i + 1] |= matches(rule, name),
                }
            }
            settle(&mut next);
            at = next;
            at[end]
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
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        _ => (),
    }
    let text = read(root, Path::new(LIST), BYTES)
        .map_err(|e| format!("Cannot use {LIST}: {}.", e.trim_end_matches('.')))?;
    parse(&text)
}
// A task worktree starts from a commit, so a list that was never committed is
// missing there. The checkout it came from still has it.
fn main_checkout(root: &Path) -> Option<PathBuf> {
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
    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub(super) fn pathspecs(&self) -> impl Iterator<Item = String> {
        self.0.iter().flat_map(Rule::pathspecs)
    }
}
