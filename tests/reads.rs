//! Native read fixtures only: no live workspace or model.
use molt::files::Inspect;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

fn fixture() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    (dir, root)
}
fn answer(root: &Path, request: &str) -> String {
    Inspect::parse(request)
        .unwrap_or_else(|| panic!("not parsed: {request}"))
        .run(root)
        .unwrap_or_else(|e| panic!("{request}: {e}"))
}
#[test]
fn exact_text_forms() {
    let (_dir, root) = fixture();
    fs::create_dir(root.join("src")).unwrap();
    assert_eq!(answer(&root, "pwd"), root.display().to_string());
    assert_eq!(answer(&root, "ls"), "src/");
    for file in [
        "a.rs",
        "a.py",
        "a.js",
        "a.jsx",
        "a.ts",
        "a.tsx",
        "a.css",
        "a.html",
        "a.go",
        "a.java",
        "a.c",
        "a.cpp",
        "a.h",
        "a.md",
        "a.rb",
        "a.swift",
        "Cargo.toml",
        "package.json",
        "a.yaml",
        "a.yml",
        "a.txt",
        "a.sh",
        "a.sql",
        "a.lock",
        "a.ini",
        "a.cfg",
        "a.xml",
        "Makefile",
        "Dockerfile",
        "README",
        "LICENSE",
        ".gitignore",
        ".editorconfig",
    ] {
        fs::write(root.join("src").join(file), file).unwrap();
        assert_eq!(answer(&root, &format!("cat src/{file}")), file);
    }
    assert!(answer(&root, "ls src").contains("a.rs"));
    fs::write(root.join("lines.txt"), "one\r\ntwo\nthree\nfour").unwrap();
    for (request, expected) in [
        ("head -n 2 lines.txt", "one\r\ntwo\n"),
        ("tail -n 2 lines.txt", "three\nfour"),
        ("sed -n '2,3p' lines.txt", "two\nthree\n"),
        ("sed -n '8,9p' lines.txt", ""),
        ("tail -n 5 lines.txt", "one\r\ntwo\nthree\nfour"),
    ] {
        assert_eq!(answer(&root, request), expected);
    }
}
#[test]
fn refuse_near_misses() {
    for script in [
        "pwd ",
        "pwd\n",
        "ls .",
        "ls -la",
        "ls .git",
        "ls a/.",
        "ls ../a",
        "ls a//b",
        "ls /tmp",
        "ls C:/tmp",
        "cat .gitignore/main.rs",
        "cat a; rm b",
        "cat a.txt; rm b",
        "cat  a.txt",
        "cat a.txt b.txt",
        "cat file.pdf",
        "cat a/./b.rs",
        "cat -a.txt",
        "cat ~/file.rs",
        "cat a.txt\nwhoami",
        "cat a.txt | sh",
        "head -1 a.txt",
        "head -n +2 a.txt",
        "tail -n -2 a.txt",
        "tail -n 0 a.txt",
        "tail -n 4294967296 a.txt",
        "sed -n 1,2p a.txt",
        "sed -n '2,1p' a.txt",
        "sed -n '1,2e' a.txt",
        "sed -n '1,2p;w out' a.txt",
        "grep -rn x $(...)",
        "grep -rn `pwd`",
        "grep -rn x ../a",
        "grep -rn x .git",
        "grep -rn -e foo",
        "grep -rn -i",
        "grep -rn x a b",
        "grep -rn x >out",
        "grep -rn x;pwd",
        "grep -rn 'x'|cat",
        "grep -rn x target",
        "git diff --output=f",
        "git -c alias.foo=!sh foo",
        "git status",
        "git status --short -b",
        "git diff --stat --stat",
        "git diff file",
        "git log --oneline -n -1",
        "git show --stat --help",
        "git show --stat HEAD:file",
        "git show --stat HEAD..main",
        "git show --stat ../file",
        "git show --stat HEAD@{1}",
        "git show --stat HEAD~2",
        "git show --stat HEAD;pwd",
        "git show --stat $(pwd)",
        "git show --stat HEAD -- file",
        "git show --stat HEAD\n",
    ] {
        assert!(Inspect::parse(script).is_none(), "{script}");
    }
}
#[test]
fn search_scope_and_sensitive_names() {
    let (_dir, root) = fixture();
    for name in [
        ".env",
        ".env.local.txt",
        "cert.pem",
        "cert.KEY",
        "id_ed25519.txt",
        "userCredentials.json",
        "login.credential.json",
        "client.API_KEY.yaml",
        "private-key.txt",
        "access-token.json",
        "service-account.json",
        "local.env",
        "local.env.json",
        "passwords.txt",
        "Keys.pfx",
        "client.SECRET.yaml",
        ".profile",
    ] {
        for script in [
            format!("ls {name}"),
            format!("cat {name}"),
            format!("head -n 1 {name}"),
            format!("tail -n 1 {name}/a.rs"),
            format!("grep -rn a {name}"),
        ] {
            assert!(Inspect::parse(&script).is_none(), "{script}");
        }
        fs::write(root.join(name), "A.b private").unwrap();
    }
    assert!(answer(&root, "ls").is_empty());
    for name in [
        ".git",
        ".private",
        "node_modules",
        "target",
        "vendor",
        "build",
        "dist",
        "secret-folder",
        "id_backup",
    ] {
        let sub = root.join(name);
        fs::create_dir(&sub).unwrap();
        fs::write(sub.join("a.txt"), "A.b private").unwrap();
    }
    fs::create_dir(root.join("src")).unwrap();
    let file = Path::new("src").join("a.rs");
    fs::write(root.join(&file), "AxB\nA.b text\na.b\n").unwrap();
    assert_eq!(
        answer(&root, "grep -rn a.b"),
        format!("{}:3:a.b\n", file.display())
    );
    assert_eq!(
        answer(&root, "grep -rn -i a.b src"),
        format!("{}:2:A.b text\n{}:3:a.b\n", file.display(), file.display())
    );
    assert_eq!(
        answer(&root, "grep -rn 'A.b text' src/a.rs"),
        format!("{}:2:A.b text\n", file.display())
    );
}
#[test]
fn search_reports_the_same_path_for_every_scope() {
    let (_dir, root) = fixture();
    let folder = Path::new("src").join("nested");
    fs::create_dir_all(root.join(&folder)).unwrap();
    let file = folder.join("a.rs");
    fs::write(root.join(&file), "needle").unwrap();
    let expected = format!("{}:1:needle\n", file.display());
    for scope in ["", " src", " src/nested", " src/nested/a.rs"] {
        assert_eq!(answer(&root, &format!("grep -rn needle{scope}")), expected);
    }
}
#[test]
fn byte_entry_and_match_caps() {
    let (_dir, root) = fixture();
    let file = root.join("a.txt");
    fs::write(&file, "x".repeat(32768)).unwrap();
    assert_eq!(answer(&root, "cat a.txt").len(), 32768);
    assert!(answer(&root, "grep -rn x").len() <= 32768);
    for data in ["x".repeat(32769), "x\0y".to_string()] {
        fs::write(&file, data).unwrap();
        assert!(Inspect::parse("cat a.txt").unwrap().run(&root).is_err());
        assert!(answer(&root, "grep -rn x").is_empty());
    }
    fs::write(&file, "x\n".repeat(501)).unwrap();
    let out = answer(&root, "grep -rn x");
    assert_eq!(out.matches(":x\n").count(), 500);
    assert!(out.contains("truncated"));
    for i in 0..1000 {
        fs::write(root.join(format!("{i}.txt")), "").unwrap();
    }
    for script in ["ls", "grep -rn x"] {
        assert!(Inspect::parse(script).unwrap().run(&root).is_err());
    }
}
#[cfg(unix)]
#[test]
fn links_and_special_files_are_not_read() {
    use std::os::unix::{fs::symlink, net::UnixListener};
    let (dir, root) = fixture();
    let outside = tempfile::tempdir().unwrap();
    let private = outside.path().join("a.txt");
    fs::write(&private, "private").unwrap();
    symlink(&private, root.join("link.txt")).unwrap();
    symlink(outside.path(), root.join("sub")).unwrap();
    fs::hard_link(&private, root.join("hard.txt")).unwrap();
    let _socket = UnixListener::bind(dir.path().join("sock.txt")).unwrap();
    for script in [
        "cat link.txt",
        "ls sub",
        "tail -n 1 sub/a.txt",
        "grep -rn private sub",
        "cat sock.txt",
        "cat hard.txt",
    ] {
        assert!(
            Inspect::parse(script).unwrap().run(&root).is_err(),
            "{script}"
        );
    }
    assert!(answer(&root, "grep -rn private").is_empty());
}

fn git(root: &Path, args: &[&str]) {
    let result = Command::new(molt::provider::executable("git").unwrap())
        .current_dir(root)
        .env_clear()
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .args([
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=test@example.invalid",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
}
#[test]
fn git_is_read_only_and_does_not_launch_helpers() {
    let (_dir, root) = fixture();
    git(&root, &["init", "-q"]);
    fs::create_dir(root.join("nested")).unwrap();
    let files = [
        "a.txt",
        ".env.local",
        "nested/id_rsa",
        "nested/secret.txt",
        "nested/credentials.json",
        "nested/credential.json",
        "nested/private_key.txt",
        "nested/API-key.yaml",
        "nested/auth.tokens.json",
        "nested/service_account.json",
        "nested/passwords.txt",
        "nested/dev.env",
        "nested/deploy.p12",
        "nested/test.key",
        "sample.pem",
    ];
    for (i, text) in ["original", "staged", "working"].iter().enumerate() {
        for file in files {
            fs::write(
                root.join(file),
                if file == "a.txt" {
                    text.to_string()
                } else {
                    format!("private-{text}")
                },
            )
            .unwrap();
        }
        if i < 2 {
            git(&root, &["add", "."]);
        }
        if i == 0 {
            git(&root, &["commit", "-qm", "initial"]);
        }
    }
    fs::write(root.join(".gitattributes"), "*.txt diff=unsafe\n").unwrap();
    for key in [
        "core.pager",
        "pager.log",
        "diff.external",
        "diff.unsafe.command",
        "diff.unsafe.textconv",
        "core.fsmonitor",
    ] {
        git(&root, &["config", key, "echo bad > marker"]);
    }
    let hook = root.join(".git/hooks/post-index-change");
    fs::create_dir_all(hook.parent().unwrap()).unwrap();
    fs::write(&hook, "#!/bin/sh\necho bad > marker\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
    }
    git(&root, &["branch", "fixture-branch"]);
    let index = root.join(".git/index");
    let original = fs::read(&index).unwrap();
    for (request, expected) in [
        ("git status --short", "a.txt"),
        ("git diff", "working"),
        ("git diff --stat", "a.txt"),
        ("git diff --cached", "staged"),
        ("git diff --cached --stat", "a.txt"),
        ("git diff --stat --cached", "a.txt"),
        ("git log --oneline -n 2", "initial"),
        ("git show --stat HEAD", "initial"),
    ] {
        let out = answer(&root, request);
        assert!(out.contains(expected), "{request}: {out}");
        assert!(!out.contains("private-"), "{request}: {out}");
        for name in &files[1..] {
            assert!(!out.contains(name), "{request}: {out}");
        }
        assert!(!root.join("marker").exists());
        assert_eq!(fs::read(&index).unwrap(), original);
    }
    for (request, expected) in [
        ("git branch", "fixture-branch"),
        ("git branch -a", "fixture-branch"),
        ("git branch --show-current", ""),
        ("git status -sb", "## "),
        ("git log --oneline -10", "initial"),
        ("git log -1 --oneline", "initial"),
    ] {
        let result = Inspect::parse_plan(request).unwrap().run(&root).unwrap();
        assert!(
            !result.trim().is_empty() && result.contains(expected),
            "{request}: {result}"
        );
        assert!(!result.contains("secret.txt"));
        assert_eq!(fs::read(&index).unwrap(), original);
        assert!(!root.join("marker").exists());
    }
    fs::write(root.join("a.txt"), "🦀".repeat(15000)).unwrap();
    let out = answer(&root, "git diff");
    assert!(out.len() <= 32768 && out.ends_with("[output truncated]"));
    git(
        &root,
        &["config", "filter.unsafe.clean", "echo bad > marker"],
    );
    fs::write(root.join(".gitattributes"), "*.txt filter=unsafe\n").unwrap();
    assert!(Inspect::parse("git diff").unwrap().run(&root).is_err());
    assert!(!root.join("marker").exists());
    assert!(
        Inspect::parse("git status --short")
            .unwrap()
            .run(&root.join("nested"))
            .is_err()
    );
}

#[test]
fn plan_discovery_and_search_stay_filtered_and_never_expand_the_shared_subset() {
    let (_dir, root) = fixture();
    for folder in ["src", "target", ".hidden", "node_modules", "my-secrets"] {
        fs::create_dir(root.join(folder)).unwrap();
        fs::write(root.join(folder).join("file.rs"), "A.b hello").unwrap();
    }
    for name in [
        ".env",
        "id_private.rs",
        "credentials.rs",
        "archive.bin",
        "secret.md",
    ] {
        fs::write(root.join(name), "A.b hello").unwrap();
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(root.join("src"), root.join("other")).unwrap();
    let name = Path::new("src").join("file.rs");
    let name = name.display();
    for (script, expected) in [
        ("rg --files", format!("{name}\n")),
        ("rg --files -g '*.rs' src", format!("{name}\n")),
        ("find . -type f -name 'file.*'", format!("{name}\n")),
        ("find ./src -name '*.md'", String::new()),
        ("rg -in 'a.b hello' .", format!("{name}:1:A.b hello\n")),
        ("rg -n \"A.b\" src", format!("{name}:1:A.b hello\n")),
        ("rg 'a.b' src", String::new()),
        ("ls -la src", "file.rs".into()),
        ("head -10 src/file.rs", "A.b hello".into()),
    ] {
        assert!(Inspect::parse(script).is_none(), "{script}");
        assert_eq!(
            Inspect::parse_plan(script).unwrap().run(&root).unwrap(),
            expected,
            "{script}"
        );
    }
}

#[test]
fn plan_never_interprets_extra_arguments_or_script_fragments() {
    for script in [
        "ls -la ../",
        "ls -la .git",
        "ls -la; rm marker",
        "ls -la > marker",
        "rg --files --hidden",
        "rg --files -g '../*'",
        "rg --pre sh needle",
        "rg -n needle | sh",
        "rg -n \"$(pwd)\"",
        "rg secret .env",
        "rg needle ../src",
        "rg -n x src && pwd",
        "find . -delete",
        "find . -name '*.rs' -exec sh {} ;",
        "find / -type f",
        "find . -name '*';pwd",
        "cat a.rs | head -2 | sh",
        "cat a.rs | tail -0",
        "cat secret.txt | head -10",
        "head -3 /etc/passwd",
        "git branch feature",
        "git branch -D main",
        "git branch --show-current && git push",
        "git status --porcelain -uall",
        "git log --oneline -0",
        "git log --oneline --output=x",
    ] {
        assert!(Inspect::parse_plan(script).is_none(), "{script}");
    }
}

#[test]
fn automatic_reads_withhold_private_key_blocks_before_selection_or_search() {
    let (_dir, root) = fixture();
    git(&root, &["init", "-q"]);
    let data =
        "-----BEGIN OPENSSH PRIVATE KEY-----\nsynthetic-only\n-----END OPENSSH PRIVATE KEY-----\n";
    fs::write(root.join("fixture.txt"), data).unwrap();
    fs::write(root.join("normal.txt"), "safe-only").unwrap();
    git(&root, &["add", "."]);
    for script in [
        "cat fixture.txt",
        "sed -n '2,2p' fixture.txt",
        "tail -n 2 fixture.txt",
        "git diff --cached",
    ] {
        let err = Inspect::parse_plan(script).unwrap().run(&root).unwrap_err();
        assert!(!err.contains("synthetic-only"));
    }
    for script in ["rg only", "grep -rn only"] {
        let results = Inspect::parse_plan(script).unwrap().run(&root).unwrap();
        assert!(results.contains("safe-only"));
        assert!(!results.contains("synthetic-only"));
    }
    // A person's explicit workbench read remains separate from automatic sharing.
    assert_eq!(
        molt::files::read(&root, Path::new("fixture.txt"), 1024).unwrap(),
        data
    );
}

fn private_list(root: &Path, list: &str) {
    fs::write(root.join(".moltignore"), list).unwrap();
}
#[test]
fn private_paths_are_withheld_from_reads_search_and_discovery() {
    let (_dir, root) = fixture();
    for folder in ["plans/deep", "docs/plans", "src"] {
        fs::create_dir_all(root.join(folder)).unwrap();
    }
    for file in [
        "notes.txt",
        "src/notes.txt",
        "src/main.rs",
        "plans/a.md",
        "plans/deep/b.md",
        "docs/plans/c.md",
        "q3.csv.txt",
        "q4.csv.txt",
    ] {
        fs::write(root.join(file), "needle\n").unwrap();
    }
    private_list(&root, "# mine\n\n/plans/\nnotes.txt\n  q*.CSV.txt  \r\n");
    let withheld = [
        "cat notes.txt",
        "cat NOTES.txt",
        "cat src/notes.txt",
        "head -n 1 plans/a.md",
        "tail -n 1 Plans/deep/b.md",
        "sed -n '1,1p' q3.csv.txt",
        "ls plans",
        "ls plans/deep",
        "ls plans/missing",
        "cat plans/missing.md",
        "grep -rn needle plans",
        "grep -rn needle src/notes.txt",
    ];
    for request in withheld {
        let out = answer(&root, request);
        assert!(out.starts_with("Not shared:"), "{request}: {out}");
    }
    for request in [
        "cat notes.txt | head -5",
        "rg --files plans",
        "rg needle ./plans",
    ] {
        let out = Inspect::parse_plan(request).unwrap().run(&root).unwrap();
        assert!(out.starts_with("Not shared:"), "{request}: {out}");
    }
    assert_eq!(answer(&root, "ls"), "docs/\nsrc/");
    assert_eq!(answer(&root, "ls src"), "main.rs");
    // The rule is tied to the project folder, so another `plans` stays shared.
    assert_eq!(answer(&root, "cat docs/plans/c.md"), "needle\n");
    let shared = ["docs/plans/c.md", "src/main.rs"].map(|p| p.split('/').collect::<PathBuf>());
    let rows = |tail: &str| {
        shared
            .each_ref()
            .map(|p| format!("{}{tail}\n", p.display()))
    };
    assert_eq!(answer(&root, "grep -rn needle"), rows(":1:needle").concat());
    for request in ["rg --files", "find . -type f"] {
        let out = Inspect::parse_plan(request).unwrap().run(&root).unwrap();
        assert_eq!(out, rows("").concat(), "{request}");
    }
    // Molt never hands over the list itself.
    assert!(Inspect::parse("cat .moltignore").is_none());
    fs::remove_file(root.join(".moltignore")).unwrap();
    assert_eq!(answer(&root, "cat notes.txt"), "needle\n");
}
#[test]
fn a_private_list_that_cannot_be_used_stops_every_read() {
    let (_dir, root) = fixture();
    git(&root, &["init", "-q"]);
    fs::write(root.join("a.txt"), "needle").unwrap();
    let requests = ["cat a.txt", "ls", "grep -rn needle", "git status --short"];
    for (list, line) in [
        ("fine.txt\n!a.txt", 2),
        ("a?.txt", 1),
        ("[ab].txt", 1),
        ("*.{csv,tsv}", 1),
        ("plans\\a.txt", 1),
        ("a.txt\\", 1),
        ("a.txt\\\u{2003}", 1),
        ("./a.txt", 1),
        ("../a.txt", 1),
        ("plans//a.txt", 1),
        ("/", 1),
        ("a\u{7}.txt", 1),
    ] {
        private_list(&root, list);
        for request in requests {
            let error = Inspect::parse(request).unwrap().run(&root).unwrap_err();
            assert!(
                error.starts_with(&format!(".moltignore, line {line}: ")),
                "{list}: {error}"
            );
            assert!(!error.contains("a.txt"), "{error}");
        }
    }
    let list = root.join(".moltignore");
    for bytes in [
        b"\xff\xfea\0.\0t\0x\0t\0".to_vec(),
        "x\n".repeat(201).into_bytes(),
        "#".repeat(8193).into_bytes(),
    ] {
        fs::write(&list, bytes).unwrap();
        for request in requests {
            let error = Inspect::parse(request).unwrap().run(&root).unwrap_err();
            assert!(error.contains(".moltignore"), "{error}");
        }
    }
    fs::remove_file(&list).unwrap();
    fs::create_dir(&list).unwrap();
    assert!(Inspect::parse("cat a.txt").unwrap().run(&root).is_err());
    #[cfg(unix)]
    {
        fs::remove_dir(&list).unwrap();
        std::os::unix::fs::symlink("missing", &list).unwrap();
        assert!(Inspect::parse("cat a.txt").unwrap().run(&root).is_err());
    }
    // Where Molt is does not depend on the list.
    assert_eq!(answer(&root, "pwd"), root.display().to_string());
}
#[test]
fn git_leaves_out_the_same_private_paths_as_the_other_reads() {
    use molt::files::Private;
    let (_dir, root) = fixture();
    git(&root, &["init", "-q"]);
    git(&root, &["config", "core.quotePath", "false"]);
    let files = [
        "keep.txt",
        "notes.txt",
        "sub/Notes.TXT",
        "plans/a.md",
        "plans/deep/b.md",
        "docs/plans/c.md",
        "a/x/y/end.txt",
        "a/end.txt",
        "app/[id]/page.txt",
        "app/i/page.txt",
        "ex*act.txt",
        "exact.txt",
        "R\u{e9}sum\u{e9}.txt",
        "deep/Re\u{301}sume\u{301}.txt",
        "\u{c9}t\u{e9}.txt",
        "計画.txt",
        "予定.txt",
        "Планы/Идеи.txt",
        "ΣΑΣΑ.txt",
        // The Kelvin sign, which is another spelling of an ASCII letter.
        "\u{212a}.txt",
    ];
    // Windows has no `*` in names.
    let files = files.map(|f| {
        if cfg!(windows) {
            f.replace('*', "+")
        } else {
            f.into()
        }
    });
    for file in &files {
        let path = root.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "one\n").unwrap();
    }
    git(&root, &["add", "."]);
    git(&root, &["commit", "-qm", "initial"]);
    git(&root, &["branch", "first"]);
    // Every file is changed twice, so both diffs list all of them.
    for text in ["two\n", "three\n"] {
        for file in &files {
            fs::write(root.join(file), text).unwrap();
        }
        if text == "two\n" {
            git(&root, &["add", "."]);
        }
    }
    // Git on macOS lists the composed form of a decomposed name.
    let composed = |s: &str| s.replace("e\u{301}", "\u{e9}").replace('\u{212a}', "K");
    let shown = |private: &Private| {
        files
            .iter()
            .filter(|f| !private.covers(Path::new(f)))
            .cloned()
            .collect::<Vec<_>>()
    };
    for (list, hidden) in [
        ("", 0),
        ("notes.txt", 2),
        ("/notes.txt", 1),
        ("plans", 3),
        ("/plans/", 2),
        ("plans/*", 2),
        ("plans/**", 2),
        ("docs/plans", 1),
        ("**/plans/*.md", 2),
        ("a/**/end.txt", 2),
        ("*.md", 3),
        ("app/\\[id]", 1),
        ("app/\\[*\\]/page.txt", 1),
        ("ex\\*act.txt", if cfg!(windows) { 0 } else { 1 }),
        ("r\u{e9}sum\u{e9}.txt", 2),
        ("RE\u{301}SUME\u{301}.TXT", 2),
        ("\u{e9}t\u{e9}.txt", 1),
        ("計画.txt", 1),
        ("計*", 1),
        ("/планы", 1),
        ("идеи.*", 1),
        ("σασ*", 1),
        ("k.txt", 1),
        ("**", 20),
        ("*", 20),
        ("\u{feff}notes.txt", 2),
    ] {
        private_list(&root, list);
        let private = Private::load(&root).unwrap();
        let expected = shown(&private);
        assert_eq!(files.len() - expected.len(), hidden, "{list}: {expected:?}");
        for request in ["git diff", "git diff --cached"] {
            let out = answer(&root, request);
            let mut seen = out
                .lines()
                .filter_map(|l| l.strip_prefix("+++ b/"))
                .map(|l| composed(l.trim_end_matches('\t')))
                .collect::<Vec<_>>();
            seen.sort();
            let mut expected = expected.iter().map(|f| composed(f)).collect::<Vec<_>>();
            expected.sort();
            assert_eq!(seen, expected, "{list}: {request}");
        }
        for request in ["git status --short", "git diff --stat --cached"] {
            let out = answer(&root, request);
            // A name also ends a longer path here, so count rows instead.
            let rows = out
                .lines()
                .filter(|l| l.contains(".txt") || l.contains(".TXT") || l.contains(".md"));
            assert_eq!(rows.count(), expected.len(), "{list}: {out}");
        }
    }
    git(&root, &["reset", "-q", "--hard"]);
    // A merge has its own way of listing files.
    git(&root, &["checkout", "-qb", "side"]);
    for file in ["Планы/Идеи.txt", "keep.txt"] {
        fs::write(root.join(file), "side\n").unwrap();
    }
    git(&root, &["commit", "-qam", "side"]);
    git(&root, &["checkout", "-q", "-"]);
    fs::write(root.join("exact.txt"), "main\n").unwrap();
    git(&root, &["commit", "-qam", "main"]);
    git(&root, &["merge", "-q", "--no-ff", "-m", "join", "side"]);
    private_list(&root, "идеи.txt");
    let out = answer(&root, "git show --stat HEAD");
    assert!(!out.contains("Идеи") && out.contains("keep.txt"), "{out}");
    private_list(&root, "/notes.txt");
    let out = answer(&root, "git show --stat first");
    assert!(
        !out.contains(" notes.txt") && out.contains("keep.txt"),
        "{out}"
    );
}
#[test]
fn a_task_worktree_keeps_the_private_list_of_its_main_checkout() {
    let (_dir, root) = fixture();
    let main = root.join("main");
    fs::create_dir(&main).unwrap();
    git(&main, &["init", "-q"]);
    fs::write(main.join("notes.txt"), "needle").unwrap();
    fs::write(main.join("own.txt"), "needle").unwrap();
    git(&main, &["add", "."]);
    git(&main, &["commit", "-qm", "initial"]);
    git(&main, &["worktree", "add", "-q", "../task"]);
    let task = root.join("task");
    // Never committed, so the new checkout has no copy.
    private_list(&main, "notes.txt");
    private_list(&task, "own.txt");
    for request in ["cat notes.txt", "cat own.txt"] {
        assert!(answer(&task, request).starts_with("Not shared:"));
    }
    assert!(answer(&task, "ls").is_empty());
    assert_eq!(answer(&main, "cat own.txt"), "needle");
    private_list(&main, "!broken");
    assert!(Inspect::parse("ls").unwrap().run(&task).is_err());
}
#[test]
fn marking_a_path_writes_one_line_that_covers_only_that_path() {
    use molt::files::{Private, private_entry};
    let (_dir, root) = fixture();
    for name in [
        "notes.txt",
        "deep/a b.txt",
        " lead.txt",
        "trail ",
        "#x.txt",
        "!x.txt",
        "app/[id].tsx",
        "q?.txt",
        "a*b.txt",
        "{x}.ts",
        "計画.md",
        "Re\u{301}sume\u{301}.txt",
    ] {
        for folder in [false, true] {
            let path = Path::new(name);
            let text = Private::edit("", path, folder, true).unwrap();
            assert_eq!(text, private_entry(path, folder).unwrap() + "\n");
            private_list(&root, &text);
            let private = Private::load(&root).unwrap();
            assert!(private.covers(path) && private.listed(path), "{name}");
            assert!(private.covers(&path.join("inside")));
            for other in [
                "other.txt",
                "in/notes.txt",
                "qq.txt",
                "a1b.txt",
                "app/i.tsx",
            ] {
                assert!(!private.covers(Path::new(other)), "{name}: {other}");
            }
            assert_eq!(Private::edit(&text, path, folder, true).unwrap(), text);
            assert_eq!(Private::edit(&text, path, folder, false).unwrap(), "");
        }
    }
    let path = Path::new("notes.txt");
    // Everything else in the list stays byte for byte.
    let old = "\u{feff}# mine\r\n*.csv\r\nplans";
    let new = Private::edit(old, path, false, true).unwrap();
    assert_eq!(new, format!("{old}\r\n/notes.txt\r\n"));
    let back = Private::edit(&new, path, false, false).unwrap();
    assert_eq!(back, format!("{old}\r\n"));
    // The same path spelled by hand is found. A wider rule is not touched.
    assert_eq!(
        Private::edit("/Notes.txt/\n", path, false, false).unwrap(),
        ""
    );
    assert_eq!(
        Private::edit("notes.txt\n", path, false, false).unwrap(),
        "notes.txt\n"
    );
    private_list(&root, "notes.txt\n");
    let private = Private::load(&root).unwrap();
    assert!(private.covers(path) && !private.listed(path));
    for (text, name) in [
        ("!keep\n", "notes.txt"),
        ("", "a\nb.txt"),
        ("", "../a.txt"),
        ("", "trail\u{3000}"),
    ] {
        assert!(
            Private::edit(text, Path::new(name), false, true).is_err(),
            "{name}"
        );
    }
    let full = format!("{}\n", "a".repeat(8185));
    assert!(Private::edit(&full, path, false, true).is_err());
}
#[test]
fn many_wildcards_are_matched_quickly() {
    use molt::files::Private;
    let (_dir, root) = fixture();
    private_list(
        &root,
        &format!("{}x\n{}\n", "**/a/".repeat(60), "*a".repeat(200)),
    );
    let private = Private::load(&root).unwrap();
    let path = "a/".repeat(200) + &"a".repeat(150) + "b";
    let start = std::time::Instant::now();
    assert!(!private.covers(Path::new(&path)));
    assert!(start.elapsed() < std::time::Duration::from_secs(2));
}
