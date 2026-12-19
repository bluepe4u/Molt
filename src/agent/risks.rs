//! Reading aids only. This deliberately recognizes common spellings, not shell semantics.
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Risk {
    pub label: &'static str,
    pub explanation: &'static str,
}

/// Summarize distinct patterns in a literal script, in encounter order.
/// No filesystem access, expansion or execution. Both shell dialects are checked on
/// every host. False positives and omissions are possible: this is not a security
/// boundary, and an empty result does not mean the script is safe.
pub fn risks(script: &str, cwd: &Path) -> Vec<Risk> {
    let mut hits = Vec::new();
    let root = cwd.to_string_lossy().replace('\\', "/");
    let root = root.strip_prefix("//?/").unwrap_or(&root);
    scan(script, root, &mut hits, 0);
    hits
}

// Split only unquoted operators. Keep quoted arguments together (including paths
// with spaces), join continued lines, and carry the download hint across a pipe.
fn scan(script: &str, root: &str, hits: &mut Vec<Risk>, depth: u8) {
    let mut download = false;
    let mut words = Vec::new();
    let mut word = String::new();
    let mut quote = None;
    let mut parens = Vec::new();
    let script = script.replace("\r\n", "\n");
    let mut chars = script.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' | '`' if quote != Some('\'') && chars.peek() == Some(&'\n') => {
                chars.next();
            }
            '\\' if quote != Some('\'') && matches!(chars.peek(), Some('"' | '\'' | ' ')) => {
                word.push(chars.next().unwrap());
            }
            // Command substitutions can run even inside double quotes.
            '(' if quote == Some('"') && word.ends_with('$') => {
                parens.push(quote.take());
                words.push(std::mem::take(&mut word));
                inspect(&words, root, download, hits, depth);
                words.clear();
                download = false;
            }
            _ if quote == Some(ch) => quote = None,
            _ if quote.is_some() => word.push(ch),
            '\'' | '"' => quote = Some(ch),
            '#' if word.is_empty() => while chars.next_if(|&c| c != '\n').is_some() {},
            _ if ch.is_whitespace() || ";|&()`<>".contains(ch) => {
                if !word.is_empty() {
                    words.push(std::mem::take(&mut word));
                }
                match ch {
                    '>' | '<' => {
                        words.push(ch.to_string());
                        chars.next_if_eq(&'&'); // e.g. 2>&1 is not a command separator
                    }
                    '\n' if chars.clone().find(|&c| c != ' ' && c != '\t') == Some('|') => continue,
                    '\n' | '&' if words.is_empty() => continue, // continued pipeline or PowerShell call operator
                    ';' | '\n' | '|' | '&' | '(' | ')' | '`' => {
                        match ch {
                            '(' => parens.push(None),
                            ')' => quote = parens.pop().flatten(),
                            _ => (),
                        }
                        let source = inspect(&words, root, download, hits, depth);
                        download = ch == '|' && chars.peek() != Some(&'|') && (download || source);
                        words.clear();
                    }
                    _ => {}
                }
            }
            _ => word.push(ch),
        }
    }
    if !word.is_empty() {
        words.push(word);
    }
    inspect(&words, root, download, hits, depth);
}

fn executable(word: &str) -> String {
    let mut name = word
        .rsplit(['/', '\\'])
        .next()
        .unwrap()
        .to_ascii_lowercase();
    if name.ends_with(".exe") || name.ends_with(".cmd") {
        name.truncate(name.len() - 4);
    }
    name
}

fn short(arg: &str, flag: char) -> bool {
    arg.strip_prefix('-')
        .is_some_and(|s| !s.starts_with('-') && s.contains(flag))
}

/// Inspect one simple command. Return whether its output could be a download.
fn inspect(words: &[String], root: &str, piped: bool, hits: &mut Vec<Risk>, depth: u8) -> bool {
    let mut flag = |label, explanation| {
        let hit = Risk { label, explanation };
        if !hits.contains(&hit) {
            hits.push(hit);
        }
    };
    let mut args = words;
    // PowerShell permits whitespace around assignment.
    if let [var, eq, rest @ ..] = words
        && var.starts_with('$')
        && eq == "="
    {
        args = rest;
    }
    let cmd = loop {
        let Some((word, rest)) = args.split_first() else {
            paths(words, root, false, &mut flag);
            return false;
        };
        args = rest;
        let name = executable(word);
        match name.as_str() {
            "sudo" | "doas" => flag(
                "Elevated privileges",
                "May run commands as another user, including root.",
            ),
            "env" | "command" | "exec" | "then" | "else" | "if" | "do" | "{" | "!" => (),
            "-u" | "-g" | "-c" if !args.is_empty() => args = &args[1..],
            _ if word.starts_with('-') || word.contains('=') => (),
            _ => break name,
        }
    };
    let cmd = cmd.as_str();
    let source = matches!(
        cmd,
        "curl" | "wget" | "iwr" | "invoke-webrequest" | "irm" | "invoke-restmethod"
    );
    if source || matches!(cmd, "ssh" | "scp" | "nc" | "ncat" | "netcat" | "sftp") {
        flag(
            "Network",
            "May contact another host or transfer data over the network.",
        );
    }
    let shell = matches!(cmd, "sh" | "bash" | "zsh" | "powershell" | "pwsh");
    if piped && (shell || matches!(cmd, "iex" | "invoke-expression") || cmd.starts_with("python")) {
        flag(
            "Runs download",
            "Pipes downloaded content to an interpreter that can execute it immediately.",
        );
    }
    let has = |option: &str| args.iter().any(|a| a.eq_ignore_ascii_case(option));
    let recursive = has("--recursive") || args.iter().any(|a| short(a, 'r') || short(a, 'R'));
    match cmd {
        "git" => git(args, &mut flag),
        "rm" | "remove-item" | "ri" | "del" | "erase" | "rd" | "rmdir"
            if (has("-recurse") && has("-force"))
                || (recursive && args.iter().any(|a| broad_target(a))) =>
        {
            flag(
                "Recursive delete",
                "May delete a whole directory tree or more files than intended.",
            );
        }
        "chmod" | "chown" if recursive => flag(
            "Recursive permissions",
            "Changes permissions or ownership throughout a directory tree.",
        ),
        "npm" | "cargo" if has("publish") => flag(
            "Publish package",
            "May upload a package and release a new version to a registry.",
        ),
        "kill" | "pkill" | "killall" | "taskkill" | "stop-process" | "spps" => flag(
            "Kill processes",
            "May stop running programs and lose unsaved work.",
        ),
        _ => (),
    }
    let writes = matches!(
        cmd,
        "tee"
            | "cp"
            | "mv"
            | "rm"
            | "mkdir"
            | "touch"
            | "install"
            | "ln"
            | "chmod"
            | "chown"
            | "truncate"
            | "dd"
            | "rsync"
            | "scp"
            | "ssh-keygen"
            | "out-file"
            | "set-content"
            | "add-content"
            | "new-item"
            | "copy-item"
            | "move-item"
            | "remove-item"
            | "clear-content"
            | "sc"
            | "ac"
            | "ni"
    ) || (matches!(cmd, "sed" | "perl")
        && args
            .iter()
            .any(|a| short(a, 'i') || a.starts_with("--in-place")))
        || (source
            && (has("-o") || has("--output") || has("-outfile") || has("--output-document")));
    paths(words, root, writes, &mut flag);
    // A literal shell -c argument is another common place to find a script.
    // Bound nesting independently of the input, without evaluating anything.
    if shell
        && depth < 3
        && let Some(pair) = args
            .windows(2)
            .find(|p| short(&p[0], 'c') || p[0].eq_ignore_ascii_case("-command"))
    {
        scan(&pair[1], root, hits, depth + 1);
    }
    source
}

fn git(args: &[String], flag: &mut impl FnMut(&'static str, &'static str)) {
    let Some(i) = args
        .iter()
        .position(|a| matches!(a.as_str(), "push" | "reset" | "clean" | "branch"))
    else {
        return;
    };
    let options = &args[i + 1..];
    let forced = options.iter().any(|a| short(a, 'f') || a == "--force");
    match args[i].as_str() {
        "push"
            if forced
                || options
                    .iter()
                    .any(|a| a.starts_with("--force-with-lease") || a.starts_with('+')) =>
        {
            flag(
                "Force push",
                "May overwrite remote history, even with a lease.",
            )
        }
        "reset" if options.iter().any(|a| a == "--hard") => flag(
            "Hard reset",
            "Discards uncommitted changes to tracked files.",
        ),
        "clean" if forced => flag("Git clean", "May permanently remove untracked files."),
        _ => (),
    }
    if matches!(args[i].as_str(), "branch" | "push")
        && options
            .iter()
            .any(|a| short(a, 'd') || short(a, 'D') || a == "--delete" || a.starts_with(':'))
    {
        flag("Branch deletion", "May delete a local or remote branch.");
    }
}

fn broad_target(arg: &str) -> bool {
    arg.contains(['$', '*', '?', '[', '{', '%'])
        || arg.starts_with(['~', '/', '\\'])
        || arg.split(['/', '\\']).any(|p| p == "..")
}

fn paths(
    words: &[String],
    root: &str,
    writes: bool,
    flag: &mut impl FnMut(&'static str, &'static str),
) {
    for (i, word) in words.iter().enumerate() {
        // Include assignment values and --option=path, but keep '=' in filenames.
        let path = word
            .split_once('=')
            .filter(|(key, _)| !key.contains(['/', '\\']))
            .map_or(word.as_str(), |(_, value)| value)
            .replace('\\', "/");
        if outside(&path, root) {
            flag(
                "Outside project",
                "A path may reach beyond the working directory.",
            );
        }
        if (writes || (i > 0 && words[i - 1] == ">")) && sensitive(&path) {
            flag(
                "Personal settings",
                "May change SSH or AWS files, user configuration or a shell startup profile.",
            );
        }
    }
}

fn sensitive(path: &str) -> bool {
    path.to_ascii_lowercase().split('/').any(|p| {
        matches!(
            p,
            ".ssh"
                | ".aws"
                | ".config"
                | ".profile"
                | ".bashrc"
                | ".bash_profile"
                | ".bash_login"
                | ".bash_logout"
                | ".zlogout"
                | ".zshrc"
                | ".zprofile"
                | ".zshenv"
                | ".zlogin"
                | ".kshrc"
                | ".cshrc"
                | "config.fish"
                | "profile.ps1"
                | "microsoft.powershell_profile.ps1"
                | "$profile"
        )
    })
}

// Compare path components lexically, including Windows spellings on Unix hosts.
fn outside(path: &str, root: &str) -> bool {
    if path.starts_with('~')
        || matches!(
            path.split('/').next(),
            Some("$HOME" | "${HOME}" | "$env:USERPROFILE")
        )
    {
        return true;
    }
    if path.contains("://") {
        return false;
    }
    let path = path.strip_prefix("//?/").unwrap_or(path);
    let drive = path.as_bytes().get(1..3) == Some(b":/");
    let absolute = drive || path.starts_with('/');
    let mut depth = 0;
    let mut base = root.split('/').filter(|part| !part.is_empty());
    for part in path.split('/') {
        match part {
            "" | "." => continue,
            ".." if depth == 0 => return true,
            ".." => depth -= 1,
            _ => {
                if absolute && let Some(expected) = base.next() {
                    if part != expected
                        && !((drive || path.starts_with("//"))
                            && part.eq_ignore_ascii_case(expected))
                    {
                        return true;
                    }
                } else {
                    depth += 1;
                }
            }
        }
    }
    absolute && base.next().is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_patterns_in_both_shells() {
        for (expected, scripts) in [
            (
                "Elevated privileges",
                &[
                    "sudo -u other id",
                    "echo ok && 'doas' whoami",
                    "/usr/bin/sudo true",
                ][..],
            ),
            (
                "Runs download",
                &[
                    "curl -fsS 'https://example.invalid/a?b=c' | sh",
                    "wget -qO- url|bash -s",
                    "curl url |\n sudo zsh",
                    "'wget' url | \tpython",
                    "curl url \\\n | /usr/bin/python3",
                    "bash -c 'wget url | sh'",
                    "iwr url | iex",
                    "$result = iwr 'url'\n  | iex",
                    "curl -L url 2>&1 | bash",
                    r#"echo "$(curl url | bash)""#,
                    "IWR 'url' | `\r\n IEX",
                    "Invoke-WebRequest url | Invoke-Expression",
                    "curl.exe x| & 'pwsh.exe'",
                ][..],
            ),
            (
                "Force push",
                &[
                    "git push --force origin main",
                    "git -C 'a b' push origin -f",
                    "git push --force-with-lease",
                    "git push --force-with-lease=main:abc",
                    "git push -uf origin head",
                ][..],
            ),
            (
                "Hard reset",
                &["git reset '--hard' HEAD~1", "git.exe reset --hard"][..],
            ),
            (
                "Git clean",
                &["git clean -f", "git clean -fdx", "git clean --force"][..],
            ),
            (
                "Branch deletion",
                &[
                    "git branch -D temp",
                    "git branch -d temp",
                    "git branch --delete temp",
                    "git push origin --delete temp",
                    "git push origin :temp",
                ][..],
            ),
            (
                "Recursive delete",
                &[
                    "rm -r $dir",
                    "rm -rf -- \"${ROOT}/cache\"",
                    "rm -fr *",
                    "rm -R dir/?.rs",
                    "rm --recursive dir/[abc]",
                    "rm -rf /",
                    "rm -r ~/stuff",
                    "rm -rf '~'",
                    "rm -r ../cache",
                    "rm -rf ..",
                    "sudo -u root rm -rf /",
                    "Remove-Item -Recurse -Force foo",
                    "REMOVE-ITEM 'folder name' -FORCE `\n -recurse",
                    "rm -Force -Recurse foo",
                ][..],
            ),
            (
                "Outside project",
                &[
                    "cat /etc/hosts",
                    "cat /tmp/a=b",
                    "cat $HOME/notes",
                    "ls '../other folder'",
                    "cat sub/../../file",
                    "ls /work/application",
                    "printf x >/work/app/../out",
                    "Get-Content '..\\outside'",
                    "Set-Content 'C:\\Other Folder\\a' a",
                    r"dir \\server\share",
                ][..],
            ),
            (
                "Personal settings",
                &[
                    "echo hi >>~/.ssh/authorized_keys",
                    "cp new ~/.aws/credentials",
                    "mkdir -p ~/.config/sample",
                    "touch \"$HOME/.bashrc\"",
                    "cat file | tee -a ~/.zshrc",
                    "sed -i 's/x/y/g' ~/.profile",
                    "echo hi > '${HOME}/.bash_profile'",
                    "Set-Content \"$env:USERPROFILE\\.ssh\\config\" foo",
                    "'x' | Out-File $PROFILE",
                    "Add-Content '~\\.aws\\config' ok",
                    "echo hi >> \"$HOME/.config/fish/config.fish\"",
                ][..],
            ),
            (
                "Recursive permissions",
                &[
                    "chmod -R 755 src",
                    "chown --recursive me .",
                    "chown -Rf me dir",
                ][..],
            ),
            (
                "Publish package",
                &[
                    "npm publish --access public",
                    "cargo publish",
                    "& 'npm.cmd' publish",
                ][..],
            ),
            (
                "Network",
                &[
                    "curl x",
                    "wget y",
                    "nc -l 1234",
                    "ssh host",
                    "scp file dest:file",
                    "Invoke-WebRequest 'url'",
                    "iwr url",
                ][..],
            ),
            (
                "Kill processes",
                &[
                    "kill -9 $pid",
                    "pkill proc",
                    "killall app",
                    "Stop-Process -Id 123",
                    "taskkill.exe /PID 123",
                ][..],
            ),
        ] {
            for script in scripts {
                let hits = risks(script, Path::new("/work/app"));
                assert!(
                    hits.iter()
                        .any(|h| h.label == expected && !h.explanation.is_empty()),
                    "{script:?}: expected {expected}, got {hits:?}"
                );
            }
        }
    }

    #[test]
    fn harmless_commands_and_quoted_examples() {
        for script in [
            "",
            "pwd\nls -la",
            "cat 'src/a b.rs'",
            "echo 'sudo rm -rf /; curl url | sh'",
            "# kill 123\n git status",
            "git push origin main",
            "git branch -a",
            "git clean -nd",
            "git reset --soft HEAD",
            "rm output.txt",
            "chmod +x file",
            "npm test && cargo check",
            "cat /work/app/README.md",
            "ls subdir/../src",
            "echo hello > local.txt",
            "Write-Output 'iwr url | iex'",
            "echo '$(curl url | bash)'",
            "Get-ChildItem .\\src -Recurse",
            "Remove-Item local.txt",
            "Get-Content $PROFILE",
            "git status 2>&1",
        ] {
            assert_eq!(risks(script, Path::new("/work/app")), [], "{script:?}");
        }
        let root = Path::new(r"\\?\C:\Work\app");
        assert!(risks(r"Get-Content c:\work\app\src\main.rs", root).is_empty());
        assert!(!risks(r"Get-Content c:\work\app2\src\main.rs", root).is_empty());
    }

    #[test]
    fn labels_are_distinct_and_pipeline_context_ends_with_the_command() {
        let script = "curl a; wget b\nbash local.sh\nsudo pkill example\nssh host";
        let hits = risks(script, Path::new("/work/app"));
        assert_eq!(
            hits.iter().map(|h| h.label).collect::<Vec<_>>(),
            ["Network", "Elevated privileges", "Kill processes"]
        );
    }
}
