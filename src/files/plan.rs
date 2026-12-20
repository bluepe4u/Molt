//! Additional spellings for Plan only. Match the whole request, never execute it.
use super::*;

fn scope(s: &str, file: bool) -> Option<PathBuf> {
    if s == "." || s == "./" {
        return Some(PathBuf::new());
    }
    let s = s.strip_prefix("./").unwrap_or(s);
    if s.split('/').any(build_dir) {
        return None;
    }
    path(s, false).or_else(|| file.then(|| path(s, true)).flatten())
}

// One basename, optionally containing one wildcard. No shell glob expansion.
fn pattern(s: &str) -> Option<String> {
    let s = if s.starts_with(['\'', '"']) {
        s.get(1..)?.strip_suffix(&s[..1])?
    } else {
        s
    };
    if s.is_empty()
        || s.matches('*').count() > 1
        || !s
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"*._-".contains(&b))
    {
        return None;
    }
    Some(s.into())
}

fn line_selection(kind: &str, count: &[&str]) -> Option<Lines> {
    let n = match count {
        [] => 10,
        ["-n", n] => number(n)?,
        [short] => number(short.strip_prefix('-')?)?,
        _ => return None,
    };
    match kind {
        "head" => Some(Lines::Range(1, n)),
        "tail" => Some(Lines::Last(n)),
        _ => None,
    }
}

fn rg(mut args: &str) -> Option<Inspect> {
    let mut ignore = false;
    while args.starts_with('-') {
        let (flags, rest) = args.split_once(' ')?;
        if flags.len() == 1 || !flags[1..].bytes().all(|b| b"niF".contains(&b)) {
            return None;
        }
        ignore |= flags.contains('i');
        args = rest;
    }
    let (literal, target) = literal_target(args, true)?;
    Some(Inspect::Search(
        literal.into(),
        ignore,
        scope(target.unwrap_or("."), true)?,
    ))
}

impl Inspect {
    pub(crate) fn plan_hint(&self) -> &'static str {
        match self {
            Self::Git(_) => {
                "Git inspection requires a self-contained repository at the project root. Use ls or rg --files to explore files instead."
            }
            Self::Search(..) | Self::Find(..) | Self::List(_) => {
                "Choose a smaller directory or check the path with ls."
            }
            _ => {
                "Check the path with ls. For a file over 32 KiB, try sed -n '1,80p' file (1 MiB source limit)."
            }
        }
    }

    pub fn parse_plan(script: &str) -> Option<Self> {
        if let Some(request) = Self::parse(script) {
            return Some(request);
        }
        let words = script.split(' ').collect::<Vec<_>>();
        Some(match words.as_slice() {
            ["ls", "." | "./" | "-a" | "-l" | "-la" | "-al"] => Self::List(PathBuf::new()),
            ["ls", "-a" | "-l" | "-la" | "-al", dir] => Self::List(scope(dir, false)?),
            ["head" | "tail", args @ .., name] => {
                Self::Lines(path(name, true)?, line_selection(words[0], args)?)
            }
            ["cat", name, "|", kind, args @ ..] => {
                Self::Lines(path(name, true)?, line_selection(kind, args)?)
            }
            ["find", dir] | ["find", dir, "-type", "f"] | ["rg", "--files", dir] => {
                Self::Find(scope(dir, false)?, None)
            }
            ["find", dir, "-name", glob]
            | ["find", dir, "-type", "f", "-name", glob]
            | ["rg", "--files", "-g" | "--glob", glob, dir] => {
                Self::Find(scope(dir, false)?, Some(pattern(glob)?))
            }
            ["rg", "--files"] => Self::Find(PathBuf::new(), None),
            ["rg", "--files", "-g" | "--glob", glob] => {
                Self::Find(PathBuf::new(), Some(pattern(glob)?))
            }
            ["rg", ..] => rg(script.strip_prefix("rg ")?)?,
            ["git", args @ ..] => Self::Git(git::Query::parse_plan(args)?),
            _ => return None,
        })
    }
}
